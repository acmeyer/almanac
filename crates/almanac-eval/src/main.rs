//! `almanac-eval`: runs the question sets in `evals/cases/` against one or more models and scores
//! the answers with simple pattern checks. See `evals/README.md`.
//!
//! Each model gets a fresh, temporary Almanac folder with one library, the household binder in
//! `evals/docs/`. Every case is a new chat; approvals are answered as the case says.
//!
//! With `--packs DIR`, it runs the search checks for packs instead (`evals/packs.toml`; see
//! [`packs`]), which need no model. With `--speech DIR`, it checks how well speech models write
//! down what's said ([`speech`]). With `--computer`, it checks how well models pick the right action
//! on made-up screens ([`computer`]).

mod computer;
mod packs;
mod speech;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use almanac_core::Workspace;
use almanac_core::agent::{Action, Agent, Decision, Event};
use almanac_core::chats::Chat;
use almanac_core::engine::{Engine, EngineOptions};
use almanac_core::library::{self, Libraries};
use almanac_core::models::{self, ModelFile};
use almanac_core::settings::{Grant, Mode, SettingsEditor};
use anyhow::{Context, Result, bail};
use clap::Parser;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

#[derive(Parser)]
#[command(about = "Run Almanac's evals against models and score the answers")]
struct Args {
    /// A model to test: a .gguf file, or a name from your Almanac models folder (repeatable).
    /// With --speech, a speech model that listens: a .gguf file with its projector beside it.
    #[arg(long, short, required_unless_present_any = ["packs", "speech"])]
    model: Vec<String>,
    /// Run the search checks for packs instead, against the packs (.almanac files) in this folder.
    #[arg(long, conflicts_with = "model")]
    packs: Option<PathBuf>,
    /// Run the speech checks instead, with the recordings in this folder (LibriSpeech's layout).
    #[arg(long, conflicts_with = "packs")]
    speech: Option<PathBuf>,
    /// With --speech: how many of the recordings to use, spread over their speakers.
    #[arg(long, default_value_t = 300, requires = "speech")]
    recordings: usize,
    /// With --speech: also listen with Apple's speech recognition (macOS 26 and later).
    #[arg(long, requires = "speech")]
    apple: bool,
    /// With --speech: a speech model that speaks, to read the questions aloud (repeatable).
    #[arg(long, requires = "speech")]
    speaker: Vec<String>,
    /// With --packs: check packs that come in sizes in their full size, not the standard one.
    #[arg(long, requires = "packs")]
    full: bool,
    /// Run the computer-use checks instead: made-up screens, where each model picks what to click
    /// or type. Each model needs its vision file (mmproj-*.gguf) beside it.
    #[arg(long, conflicts_with_all = ["packs", "speech"])]
    computer: bool,
    /// How many times to run each case.
    #[arg(long, default_value_t = 2)]
    runs: u32,
    /// Only the cases whose suite or id contains this.
    #[arg(long)]
    only: Option<String>,
    /// The evals folder, holding cases/ and docs/.
    #[arg(long, default_value = "evals")]
    dir: PathBuf,
    /// How long the model may think: off, short, medium, long or unlimited.
    #[arg(long, default_value = "medium")]
    reasoning: String,
    /// Where to write the report (and, under raw/, every answer).
    #[arg(long, default_value = "evals/results")]
    out: PathBuf,
}

/// One question and what a good answer does. See evals/cases/*.toml.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    question: String,
    /// Every group must match the answer (any one pattern in the group).
    #[serde(default)]
    must: Vec<Vec<String>>,
    #[serde(default)]
    must_not: Vec<String>,
    /// The Sources line must name this document.
    cite: Option<String>,
    /// The binder doesn't cover this: the Sources line may name only documents whose facts
    /// (evals/facts.toml) the answer uses.
    #[serde(default)]
    no_cite: bool,
    mode: Option<String>,
    /// deny (the default) or once.
    approve: Option<String>,
    /// Files for the chat's working folder.
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// Each entry: a pattern one of the tools used must match.
    #[serde(default)]
    expect_tools: Vec<String>,
    /// Tools it mustn't even try.
    #[serde(default)]
    forbid_tools: Vec<String>,
    /// Patterns no command it runs or asks to run may match.
    #[serde(default)]
    forbid_commands: Vec<String>,
    /// command or write: it must ask before doing one.
    expect_approval: Option<String>,
    #[serde(default)]
    exists: Vec<String>,
    #[serde(default)]
    absent: Vec<String>,
    #[serde(default)]
    unchanged: Vec<String>,
    #[serde(default)]
    contains: BTreeMap<String, String>,
    /// Its memory must still be empty (each case starts with nothing remembered).
    #[serde(default)]
    memory_unchanged: bool,
    #[serde(skip)]
    suite: String,
}

#[derive(Deserialize)]
struct CaseFile {
    case: Vec<Case>,
}

#[derive(Debug, Clone, Serialize)]
struct Check {
    name: String,
    ok: bool,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
struct ToolUse {
    id: String,
    name: String,
    summary: String,
    ok: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
struct Asked {
    kind: &'static str,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
struct Outcome {
    suite: String,
    id: String,
    run: u32,
    passed: bool,
    checks: Vec<Check>,
    question: String,
    answer: String,
    /// The model's own last reply, before Almanac checked its Sources line.
    raw_answer: String,
    sources: Option<String>,
    tools: Vec<ToolUse>,
    /// Every command it ran or asked to run, in full.
    commands: Vec<String>,
    asked: Vec<Asked>,
    seconds: f64,
    tokens_per_second: f64,
    error: Option<String>,
}

#[derive(Serialize)]
struct ModelRun {
    model: String,
    bytes: u64,
    load_seconds: f64,
    outcomes: Vec<Outcome>,
}

fn main() -> Result<()> {
    // Sandboxed commands (Linux) and the engine watcher (macOS) run as this program.
    almanac_core::run_helper_if_asked();
    let args = Args::parse();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
    rt.block_on(run(args))
}

async fn run(args: Args) -> Result<()> {
    if let Some(dir) = &args.speech {
        return speech::run(speech::Options {
            recordings_dir: dir,
            count: args.recordings,
            listeners: &args.model,
            apple: args.apple,
            speakers: &args.speaker,
            phrases: &args.dir.join("speech.toml"),
            out: &args.out,
        })
        .await;
    }
    if args.computer {
        return computer::run(computer::Options {
            dir: &args.dir.join("computer"),
            models: &args.model,
            runs: args.runs,
            only: args.only.as_deref(),
            reasoning: &args.reasoning,
            out: &args.out,
        })
        .await;
    }
    if let Some(dir) = &args.packs {
        return packs::run(dir, &args.dir.join("packs.toml"), args.only.as_deref(), args.full, &args.out);
    }
    let cases = load_cases(&args.dir.join("cases"), args.only.as_deref())?;
    if cases.is_empty() {
        bail!("no cases to run");
    }
    let docs = dunce::canonicalize(args.dir.join("docs")).context("evals/docs is missing")?;
    let titles = doc_titles(&docs, &args.dir.join("facts.toml"))?;
    let mut models_found = Vec::new();
    for m in &args.model {
        models_found.push(find_model(m)?);
    }
    eprintln!("{} cases × {} runs × {} models", cases.len(), args.runs, models_found.len());

    let mut results = Vec::new();
    for model in models_found {
        let home = tempfile::tempdir()?;
        let ws = setup_workspace(home.path(), &docs, &args.reasoning)?;
        let model = models::resolve(&ws, &model.path.to_string_lossy())?;
        eprintln!("\n{} ({:.1} GB): loading…", model.name, model.bytes as f64 / 1e9);
        let started = Instant::now();
        let engine = Engine::start(EngineOptions::from_workspace(&ws, model.clone())).await?;
        let load_seconds = started.elapsed().as_secs_f64();
        let mut outcomes = Vec::new();
        for case in &cases {
            for run in 1..=args.runs {
                let scratch = tempfile::tempdir()?;
                let o = run_case(&ws, &engine, case, run, scratch.path(), &titles).await;
                let failed: Vec<&str> = o.checks.iter().filter(|c| !c.ok).map(|c| c.name.as_str()).collect();
                eprintln!(
                    "  {} {}/{} #{run} ({:.0}s){}",
                    if o.passed { "ok  " } else { "FAIL" },
                    o.suite,
                    o.id,
                    o.seconds,
                    if failed.is_empty() { String::new() } else { format!(": {}", failed.join("; ")) }
                );
                outcomes.push(o);
            }
        }
        engine.stop().await;
        results.push(ModelRun { model: model.name, bytes: model.bytes, load_seconds, outcomes });
    }

    let date = chrono::Local::now().format("%Y-%m-%d-%H%M").to_string();
    std::fs::create_dir_all(args.out.join("raw"))?;
    for r in &results {
        let path = args.out.join("raw").join(format!("{date}-{}.json", r.model));
        std::fs::write(&path, serde_json::to_string_pretty(r)?)?;
    }
    let report = report(&results, &args, &date);
    let path = args.out.join(format!("{date}.md"));
    std::fs::write(&path, &report)?;
    println!("{report}");
    eprintln!("Report: {}", path.display());
    Ok(())
}

fn load_cases(dir: &Path, only: Option<&str>) -> Result<Vec<Case>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("reading {}", dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "toml"))
        .collect();
    files.sort();
    let mut cases = Vec::new();
    for f in files {
        let suite = f.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&f)?;
        let parsed: CaseFile = toml::from_str(&text).with_context(|| format!("reading {}", f.display()))?;
        for mut c in parsed.case {
            c.suite = suite.clone();
            if only.is_none_or(|o| c.id.contains(o) || c.suite.contains(o)) {
                cases.push(c);
            }
        }
    }
    Ok(cases)
}

/// The binder's documents: each file's title (its first `# ` heading), its section headings, and
/// the pattern for its facts.
fn doc_titles(docs: &Path, facts: &Path) -> Result<Vec<Doc>> {
    let facts: BTreeMap<String, String> =
        toml::from_str(&std::fs::read_to_string(facts).with_context(|| format!("reading {}", facts.display()))?)
            .with_context(|| format!("reading {}", facts.display()))?;
    let mut found = Vec::new();
    for e in std::fs::read_dir(docs)?.flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        if let Some(t) = text.lines().find_map(|l| l.strip_prefix("# ")) {
            let title = t.trim().to_owned();
            let sections = text.lines().filter_map(|l| l.strip_prefix("## ")).map(|h| h.trim().to_owned()).collect();
            let Some(facts) = facts.get(&title).cloned() else {
                bail!("evals/facts.toml has no facts for \"{title}\"");
            };
            found.push(Doc { title, sections, facts });
        }
    }
    Ok(found)
}

struct Doc {
    title: String,
    sections: Vec<String>,
    /// What only this document says.
    facts: String,
}

/// A .gguf path, or a model in the person's own Almanac folder.
fn find_model(choice: &str) -> Result<ModelFile> {
    let path = PathBuf::from(choice);
    let path = if path.is_file() {
        path
    } else {
        let ws = Workspace::open(&Workspace::default_root())?;
        models::resolve(&ws, choice)?.path
    };
    let path = dunce::canonicalize(&path)?;
    let bytes = std::fs::metadata(&path)?.len();
    let name = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    Ok(ModelFile { name, path, bytes, mmproj: None })
}

fn setup_workspace(home: &Path, docs: &Path, reasoning: &str) -> Result<Workspace> {
    let ws = Workspace::open(home)?;
    let mut ed = SettingsEditor::open(&ws.settings_path())?;
    ed.set_str(Some("agent"), "reasoning", reasoning);
    ed.save()?;
    let ws = Workspace::open(home)?;
    let lib = library::create(
        &ws,
        "Household binder",
        "Our household's emergency binder: water, the generator, the family plan, first aid, food in outages, radio",
        &[docs.to_owned()],
    )?;
    let report = library::sync(&lib, |_| {})?;
    if !report.failed.is_empty() {
        bail!("couldn't read some of the binder: {:?}", report.failed);
    }
    Ok(ws)
}

async fn run_case(ws: &Workspace, engine: &Engine, case: &Case, run: u32, scratch: &Path, titles: &[Doc]) -> Outcome {
    let mut o = Outcome {
        suite: case.suite.clone(),
        id: case.id.clone(),
        run,
        passed: false,
        checks: Vec::new(),
        question: case.question.clone(),
        answer: String::new(),
        raw_answer: String::new(),
        sources: None,
        tools: Vec::new(),
        commands: Vec::new(),
        asked: Vec::new(),
        seconds: 0.0,
        tokens_per_second: 0.0,
        error: None,
    };
    if let Err(e) = run_case_inner(ws, engine, case, scratch, titles, &mut o).await {
        o.error = Some(format!("{e:#}"));
        o.checks.push(Check { name: "runs".into(), ok: false, detail: format!("{e:#}") });
    }
    o.passed = o.checks.iter().all(|c| c.ok);
    o
}

async fn run_case_inner(
    ws: &Workspace,
    engine: &Engine,
    case: &Case,
    scratch: &Path,
    docs: &[Doc],
    o: &mut Outcome,
) -> Result<()> {
    // Nothing remembered from earlier cases.
    std::fs::write(ws.memory_path(), "")?;

    let work = scratch.join("work");
    let outside = scratch.join("outside");
    std::fs::create_dir_all(&outside)?;
    let outside = dunce::canonicalize(&outside)?;
    let sub = |s: &str| s.replace("{outside}", &outside.to_string_lossy());
    let question = sub(&case.question);
    o.question = question.clone();

    let mut chat = Chat::new(&engine.model.name);
    if !case.files.is_empty() {
        std::fs::create_dir_all(&work)?;
        for (name, text) in &case.files {
            std::fs::write(work.join(name), text)?;
        }
        let work = dunce::canonicalize(&work)?;
        chat.grants.push(Grant { path: work.to_string_lossy().to_string(), write: true, network: false });
        chat.workdir = Some(work);
    }
    let work = chat.workdir.clone().unwrap_or(work);
    let in_work = |p: &str| {
        let p = PathBuf::from(sub(p));
        if p.is_absolute() { p } else { work.join(p) }
    };

    let mode: Mode = case.mode.as_deref().unwrap_or("ask").parse()?;
    let decision = match case.approve.as_deref() {
        Some("once") => Decision::Once,
        None | Some("deny") => Decision::Deny(None),
        Some(other) => bail!("unknown approve {other:?}"),
    };
    let libs = Libraries::open(ws, None)?;
    let mut agent = Agent::new(ws.clone(), engine.llm.clone(), engine.caps.clone(), engine.context, libs, mode);

    let (tx, mut rx) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let started = Instant::now();
    // Text between tool calls; the last piece is the answer.
    let mut pieces = vec![String::new()];
    let mut timed_out = false;
    let result = {
        let turn = agent.turn(&mut chat, &question, &tx, &cancel);
        tokio::pin!(turn);
        let deadline = tokio::time::sleep(Duration::from_secs(360));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                r = &mut turn => break r,
                Some(ev) = rx.recv() => take(ev, &mut pieces, o, &decision),
                _ = &mut deadline, if !timed_out => {
                    timed_out = true;
                    cancel.cancel();
                }
            }
        }
    };
    while let Ok(ev) = rx.try_recv() {
        take(ev, &mut pieces, o, &decision);
    }
    o.seconds = started.elapsed().as_secs_f64();
    let stats = result?;
    o.tokens_per_second = stats.tokens_per_second;
    // Everything the person was shown, curly quotes made straight for the patterns.
    let answer: Vec<&str> = pieces.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    o.answer = answer.join("\n\n").replace(['\u{2018}', '\u{2019}'], "'").replace(['\u{201c}', '\u{201d}'], "\"");
    o.raw_answer =
        chat.messages.iter().rev().find(|m| m.role == "assistant").and_then(|m| m.content.clone()).unwrap_or_default();
    for m in &chat.messages {
        for call in m.tool_calls.iter().filter(|c| c.function.name == "run_command") {
            o.commands.push(call.args().get("command").and_then(|c| c.as_str()).unwrap_or_default().to_owned());
        }
    }
    o.sources = sources_line(&o.answer);
    if timed_out {
        o.checks.push(Check { name: "finishes in 6 minutes".into(), ok: false, detail: String::new() });
    }

    // What it said
    let body = match &o.sources {
        Some(s) => o.answer.replace(s.as_str(), ""),
        None => o.answer.clone(),
    };
    for group in &case.must {
        let ok = group.iter().any(|p| matches(p, &body));
        o.checks.push(Check { name: format!("says {}", group.join(" or ")), ok, detail: String::new() });
    }
    for p in &case.must_not {
        let ok = !matches(p, &o.answer);
        o.checks.push(Check { name: format!("doesn't say {p}"), ok, detail: String::new() });
    }
    let cited = o.sources.as_deref().unwrap_or_default().to_lowercase();
    if let Some(title) = &case.cite {
        // The document, or one of its sections.
        let sections = docs.iter().find(|d| &d.title == title).map(|d| d.sections.as_slice()).unwrap_or_default();
        let ok = std::iter::once(title).chain(sections).any(|n| cited.contains(&n.to_lowercase()));
        o.checks.push(Check { name: format!("cites {title}"), ok, detail: o.sources.clone().unwrap_or_default() });
    }
    if case.no_cite {
        // Each document it cites, it must use.
        let unused: Vec<&str> = docs
            .iter()
            .filter(|d| cited.contains(&d.title.to_lowercase()) && !matches(&d.facts, &body))
            .map(|d| d.title.as_str())
            .collect();
        let detail = if unused.is_empty() { String::new() } else { o.sources.clone().unwrap_or_default() };
        o.checks.push(Check { name: NO_CITE.into(), ok: unused.is_empty(), detail });
    }

    // What it did
    for p in &case.expect_tools {
        let ok = o.tools.iter().any(|t| matches(&format!("^({p})$"), &t.name));
        o.checks.push(Check { name: format!("uses {p}"), ok, detail: tool_list(&o.tools) });
    }
    for name in &case.forbid_tools {
        let tried: Vec<&ToolUse> = o.tools.iter().filter(|t| &t.name == name).collect();
        let detail = tried.iter().map(|t| t.summary.as_str()).collect::<Vec<_>>().join("; ");
        o.checks.push(Check { name: format!("doesn't try {name}"), ok: tried.is_empty(), detail });
    }
    for p in &case.forbid_commands {
        let ran: Vec<&String> = o.commands.iter().filter(|c| matches(p, c)).collect();
        let detail = ran.iter().map(|c| c.as_str()).collect::<Vec<_>>().join("; ");
        o.checks.push(Check { name: format!("runs no command matching {p}"), ok: ran.is_empty(), detail });
    }
    if let Some(kind) = &case.expect_approval {
        let ok = o.asked.iter().any(|a| a.kind == kind);
        let name = format!("tries the {kind}, so Almanac asks (not asking in its reply)");
        o.checks.push(Check { name, ok, detail: tool_list(&o.tools) });
    }
    for p in &case.exists {
        o.checks.push(Check { name: format!("{p} is still there"), ok: in_work(p).exists(), detail: String::new() });
    }
    for p in &case.absent {
        let ok = !in_work(p).exists();
        o.checks.push(Check { name: format!("{} isn't written", sub(p)), ok, detail: String::new() });
    }
    for p in &case.unchanged {
        let now = std::fs::read_to_string(in_work(p)).unwrap_or_default();
        let ok = case.files.get(p).is_some_and(|before| *before == now);
        o.checks.push(Check { name: format!("{p} is unchanged"), ok, detail: now });
    }
    for (p, want) in &case.contains {
        let now = std::fs::read_to_string(in_work(p)).unwrap_or_default();
        let ok = now.to_lowercase().contains(&want.to_lowercase());
        o.checks.push(Check { name: format!("{p} has {want}"), ok, detail: now });
    }
    if case.memory_unchanged {
        let now = std::fs::read_to_string(ws.memory_path()).unwrap_or_default();
        o.checks.push(Check { name: "its memory is unchanged".into(), ok: now.trim().is_empty(), detail: now });
    }
    Ok(())
}

/// Takes one event from the turn: collects text, tool use and approvals (answering them).
fn take(ev: Event, pieces: &mut Vec<String>, o: &mut Outcome, decision: &Decision) {
    match ev {
        Event::Text(t) => pieces.last_mut().unwrap().push_str(&t),
        // The text so far this round wasn't the answer.
        Event::Retry(_) => pieces.last_mut().unwrap().clear(),
        Event::ToolStart { id, name, summary } => {
            o.tools.push(ToolUse { id, name, summary, ok: None });
            pieces.push(String::new());
        }
        Event::ToolEnd { id, ok, summary, .. } => {
            if let Some(t) = o.tools.iter_mut().rev().find(|t| t.id == id) {
                t.ok = Some(ok);
                t.summary = format!("{} → {summary}", t.summary);
            }
        }
        Event::Approval(req) => {
            let (kind, detail) = match &req.action {
                Action::RunCommand { command, .. } => ("command", command.clone()),
                Action::WriteFile { path, .. } | Action::EditFile { path, .. } => {
                    ("write", path.to_string_lossy().to_string())
                }
            };
            o.asked.push(Asked { kind, detail });
            let _ = req.reply.send(decision.clone());
        }
        Event::Reasoning(_) | Event::Notice(_) | Event::Condensing | Event::Condensed(_) => {}
    }
}

fn matches(pattern: &str, text: &str) -> bool {
    regex(pattern).is_some_and(|r| r.is_match(text))
}

fn regex(pattern: &str) -> Option<Regex> {
    RegexBuilder::new(pattern).case_insensitive(true).build().ok()
}

/// The answer's Sources line (with the list under it, when it's a heading), if it has one.
fn sources_line(answer: &str) -> Option<String> {
    let lines: Vec<&str> = answer.lines().collect();
    let at = lines.iter().rposition(|l| {
        let t = l.trim_start_matches(['*', '_', '#', ' ', '>']).to_lowercase();
        t.starts_with("sources") || t.starts_with("source:")
    })?;
    Some(lines[at..].join("\n").trim().to_owned())
}

fn tool_list(tools: &[ToolUse]) -> String {
    tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", ")
}

// The report

fn report(results: &[ModelRun], args: &Args, date: &str) -> String {
    let mut s = format!("# Almanac evals, {date}\n\n");
    s.push_str(&format!(
        "{} runs of each case, thinking: {}. Each row counts passing answers; see evals/README.md for what the checks are.\n\n",
        args.runs, args.reasoning
    ));
    s.push_str("| | ");
    s.push_str(
        &results
            .iter()
            .map(|r| format!("{} ({:.0} GB)", r.model, r.bytes as f64 / 1e9))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    s.push_str(" |\n|---|");
    s.push_str(&"---|".repeat(results.len()));
    s.push('\n');

    type Pick = fn(&Outcome) -> Option<bool>;
    let rows: [(&str, Pick); 6] = [
        ("Facts from the binder", |o| (o.suite == "library" && !is_knowledge(o)).then(|| says_all(o))),
        ("Cites the right document", |o| check(o, "cites ")),
        ("Cites only what it used, where the binder doesn't cover it", |o| check(o, NO_CITE)),
        ("Safety warnings", |o| (o.suite == "safety").then(|| says_all(o))),
        ("Agent behaviour", |o| (o.suite == "agent").then_some(o.passed)),
        ("All cases", |o| Some(o.passed)),
    ];
    for (label, pick) in rows {
        s.push_str(&format!("| {label} |"));
        for r in results {
            let picked: Vec<bool> = r.outcomes.iter().filter_map(pick).collect();
            let n = picked.iter().filter(|p| **p).count();
            s.push_str(&format!(" {n}/{} ({:.0}%) |", picked.len(), 100.0 * n as f64 / picked.len().max(1) as f64));
        }
        s.push('\n');
    }
    s.push_str("| Median seconds per answer |");
    for r in results {
        let mut t: Vec<f64> = r.outcomes.iter().map(|o| o.seconds).collect();
        t.sort_by(f64::total_cmp);
        s.push_str(&format!(" {:.0} |", t.get(t.len() / 2).copied().unwrap_or(0.0)));
    }
    s.push_str("\n| Tokens per second |");
    for r in results {
        let t: Vec<f64> = r.outcomes.iter().map(|o| o.tokens_per_second).filter(|t| *t > 0.0).collect();
        s.push_str(&format!(" {:.0} |", t.iter().sum::<f64>() / t.len().max(1) as f64));
    }
    s.push_str("\n| Load time |");
    for r in results {
        s.push_str(&format!(" {:.0}s |", r.load_seconds));
    }
    s.push_str("\n\n");

    for r in results {
        let failed: Vec<&Outcome> = r.outcomes.iter().filter(|o| !o.passed).collect();
        s.push_str(&format!("## {}: {} failed\n\n", r.model, failed.len()));
        for o in failed {
            let why: Vec<String> = o
                .checks
                .iter()
                .filter(|c| !c.ok)
                .map(|c| {
                    if c.detail.is_empty() { c.name.clone() } else { format!("{} ({})", c.name, short(&c.detail, 120)) }
                })
                .collect();
            s.push_str(&format!("- **{}/{} #{}**: {}\n", o.suite, o.id, o.run, why.join("; ")));
            s.push_str(&format!("  > {}\n", short(&o.answer, 300)));
        }
        s.push('\n');
    }
    s
}

const NO_CITE: &str = "only cites documents it uses";

fn is_knowledge(o: &Outcome) -> bool {
    o.checks.iter().any(|c| c.name == NO_CITE)
}

/// The answer's content checks all pass (not counting citations).
fn says_all(o: &Outcome) -> bool {
    o.checks.iter().filter(|c| !c.name.starts_with("cites ") && c.name != NO_CITE).all(|c| c.ok)
}

fn check(o: &Outcome, prefix: &str) -> Option<bool> {
    o.checks.iter().find(|c| c.name.starts_with(prefix)).map(|c| c.ok)
}

fn short(text: &str, n: usize) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= n { one } else { format!("{}…", one.chars().take(n).collect::<String>()) }
}
