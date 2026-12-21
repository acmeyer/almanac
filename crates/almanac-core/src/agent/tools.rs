//! The assistant's tools: their descriptions for the model, the checks before they run, and
//! running them.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::access::Access;
use crate::fsutil::{self, display};
use crate::library::{Libraries, extract};
use crate::sandbox;
use crate::settings::Mode;
use crate::undo::Undo;
use crate::workspace::Workspace;

const READ_LINES_DEFAULT: usize = 400;
const READ_LINES_MAX: usize = 2000;
const MAX_RESULT_CHARS: usize = 40_000;
const COMMAND_OUTPUT_CHARS: usize = 20_000;

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": { "type": "object", "properties": properties, "required": required },
        }
    })
}

/// The tools offered to the model.
pub fn definitions(libraries: bool, mode: Mode) -> Vec<Value> {
    let mut t = Vec::new();
    if libraries {
        t.push(tool(
            "search_library",
            "Keyword search over the offline libraries. Returns the best-matching passages, each with an id for \
             read_passage. Use a few specific keywords, not a sentence.",
            json!({
                "query": {"type": "string", "description": "Keywords, e.g. 'generator carbon monoxide garage'"},
                "library": {"type": "string", "description": "Optional: search only this library (its [id])"}
            }),
            &["query"],
        ));
        t.push(tool(
            "read_passage",
            "Read about 5,000 characters of a library document, starting at a passage from search_library.",
            json!({"id": {"type": "string", "description": "A passage id from search_library, like 'survival:1234'"}}),
            &["id"],
        ));
    }
    t.push(tool(
        "list_files",
        "List a folder's files and subfolders, or find files matching a glob pattern under it.",
        json!({
            "path": {"type": "string", "description": "Folder to list; defaults to the current folder"},
            "pattern": {"type": "string", "description": "Optional glob, searched in all subfolders, e.g. '**/*.md'"}
        }),
        &[],
    ));
    t.push(tool(
        "read_file",
        "Read a file. Text comes with line numbers (not part of the file). PDF, Word, EPUB and HTML files are \
         read as text.",
        json!({
            "path": {"type": "string"},
            "offset": {"type": "integer", "description": "First line to read (1-based)"},
            "limit": {"type": "integer", "description": "Number of lines (default 400)"}
        }),
        &["path"],
    ));
    t.push(tool(
        "grep",
        "Search file contents with a regular expression. Returns matching lines as path:line: text.",
        json!({
            "pattern": {"type": "string", "description": "Regular expression"},
            "path": {"type": "string", "description": "Folder or file to search; defaults to the current folder"},
            "glob": {"type": "string", "description": "Only files matching this glob, e.g. '*.rs'"},
            "ignore_case": {"type": "boolean"}
        }),
        &["pattern"],
    ));
    if mode != Mode::ReadOnly {
        t.push(tool(
            "write_file",
            "Create a file, or replace a file's whole contents. Creates missing folders.",
            json!({"path": {"type": "string"}, "content": {"type": "string"}}),
            &["path", "content"],
        ));
        t.push(tool(
            "edit_file",
            "Replace exact text in a file. old_text must match the file exactly (without line numbers) and appear \
             once, unless replace_all is true.",
            json!({
                "path": {"type": "string"},
                "old_text": {"type": "string"},
                "new_text": {"type": "string"},
                "replace_all": {"type": "boolean"}
            }),
            &["path", "old_text", "new_text"],
        ));
    }
    if mode == Mode::ReadOnly && sandbox::kind() == sandbox::Kind::None {
        return t;
    }
    let shell = if cfg!(windows) { "PowerShell" } else { "bash" };
    t.push(tool(
        "run_command",
        &format!(
            "Run a {shell} command and get its output and exit code. Use it to run programs, scripts, builds and \
             tests. Commands have no input: don't start interactive programs. Almanac asks the person before \
             any command that needs their approval, such as one that deletes files, so call this directly \
             rather than asking them first."
        ),
        json!({
            "command": {"type": "string"},
            "cwd": {"type": "string", "description": "Folder to run in; defaults to the current folder"},
            "timeout": {"type": "integer", "description": "Seconds before it is stopped"}
        }),
        &["command"],
    ));
    // Memory is a file too: a read-only chat reads it but can't change it.
    if mode != Mode::ReadOnly {
        t.push(tool(
            "remember",
            "Save a short note about the person to your memory, for later chats.",
            json!({"note": {"type": "string", "description": "One fact, e.g. 'Daughter Maya (7) is allergic to penicillin.'"}}),
            &["note"],
        ));
        t.push(tool(
            "forget",
            "Delete notes from your memory: the note as written, or words in it.",
            json!({"note": {"type": "string"}}),
            &["note"],
        ));
    }
    t
}

/// Something the person is asked to approve.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    WriteFile { path: PathBuf, content: String, new_file: bool },
    EditFile { path: PathBuf, old_text: String, new_text: String },
    RunCommand { command: String, cwd: PathBuf, sandboxed: bool, network: bool, destructive: bool },
}

impl Action {
    /// What kind of approval "always for this chat" covers.
    pub fn is_command(&self) -> bool {
        matches!(self, Action::RunCommand { .. })
    }
}

pub enum Check {
    Ready,
    Ask(Action),
    Refuse(String),
}

/// What the person has allowed for the rest of a chat.
#[derive(Debug, Clone, Default)]
pub struct Allowances {
    pub writes: bool,
    pub commands: bool,
}

pub struct Ctx<'a> {
    pub ws: &'a Workspace,
    pub access: &'a Access,
    pub libs: &'a Libraries,
    pub undo: &'a Undo,
    pub chat_id: &'a str,
    pub workdir: &'a Path,
    pub known: &'a mut BTreeSet<String>,
    pub command_timeout: u64,
    pub cancel: &'a CancellationToken,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SourceRef {
    /// The passage, `<library>:<passage>`, for a library document; empty for a file it read.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub title: String,
    pub library: String,
    pub location: String,
    /// The section, for search results (models cite "Title › Section").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub heading: String,
    /// What the model was shown of it (a search result's excerpt, a passage, the lines of a file):
    /// an answer drawn from it can be traced back to it.
    #[serde(skip)]
    pub excerpt: String,
    /// The passages it saw there: from `id` on, for a document it opened.
    #[serde(skip)]
    pub span: Vec<String>,
    /// The passages to mark when it's shown (`id` is the one to show first): those the answer
    /// drew on, or failing that, what was read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub marks: Vec<String>,
    /// `marks` are the passages the answer drew on, not just what was read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub matched: bool,
}

#[derive(Default)]
pub struct Outcome {
    /// What the model sees.
    pub text: String,
    /// A line for the person.
    pub summary: String,
    pub ok: bool,
    /// A document it read.
    pub source: Option<SourceRef>,
    /// Documents it saw in search results (it may cite what a snippet said).
    pub seen: Vec<SourceRef>,
    /// The file change it made, in the undo history.
    pub change: Option<u64>,
    /// The file it wrote, for the person to open.
    pub file: Option<PathBuf>,
}

impl Outcome {
    fn ok(text: String, summary: String) -> Self {
        Outcome { text, summary, ok: true, ..Default::default() }
    }
    fn err(message: String) -> Self {
        Outcome { summary: message.clone(), text: format!("Error: {message}"), ..Default::default() }
    }
}

/// Paths in what the model sees are written out in full: `~` inside a command means the
/// sandbox's own home folder, not the person's.
fn full(path: &Path) -> String {
    path.display().to_string()
}

fn s<'a>(args: &'a Value, key: &str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or("")
}

/// A short description of a call, for the person.
pub fn describe(name: &str, args: &Value) -> String {
    let short = |t: &str| -> String {
        let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if one.chars().count() > 80 { one.chars().take(79).collect::<String>() + "…" } else { one }
    };
    match name {
        "search_library" => format!("Searching for \"{}\"", short(s(args, "query"))),
        "read_passage" => format!("Reading {}", s(args, "id")),
        "list_files" => {
            let p = s(args, "path");
            let pat = s(args, "pattern");
            match (p.is_empty(), pat.is_empty()) {
                (_, false) => format!("Finding {pat}{}", if p.is_empty() { String::new() } else { format!(" in {p}") }),
                (true, true) => "Listing files".into(),
                (false, true) => format!("Listing {p}"),
            }
        }
        "read_file" => format!("Reading {}", s(args, "path")),
        "grep" => format!("Searching files for {}", short(s(args, "pattern"))),
        "write_file" => format!("Writing {}", s(args, "path")),
        "edit_file" => format!("Editing {}", s(args, "path")),
        "run_command" => format!("Running: {}", short(s(args, "command"))),
        "remember" => format!("Remembering: {}", short(s(args, "note"))),
        "forget" => format!("Forgetting: {}", short(s(args, "note"))),
        other => format!("Using {other}"),
    }
}

/// Return whether a file already exists. Check again when the tool runs after approval.
fn write_target_exists(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(meta) if meta.is_dir() => bail!("{} is a folder. Include the file name in the path.", full(path)),
        Ok(_) => bail!("{} isn't a regular file", full(path)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("checking {}", full(path))),
    }
}

/// Checks a call before it runs: whether it's allowed, and whether the person must approve it.
pub fn check(ctx: &Ctx<'_>, name: &str, args: &Value, allow: &Allowances) -> Check {
    let mode = ctx.access.mode;
    match name {
        "write_file" | "edit_file" => {
            let path = match ctx.access.check_write(ctx.workdir, s(args, "path")) {
                Ok(p) => p,
                Err(e) => return Check::Refuse(format!("{e:#}")),
            };
            let exists = match write_target_exists(&path) {
                Ok(exists) => exists,
                Err(e) => return Check::Refuse(format!("{e:#}")),
            };
            if name == "edit_file" && !exists {
                return Check::Refuse(format!("{} doesn't exist", full(&path)));
            }
            if mode == Mode::Auto || allow.writes {
                return Check::Ready;
            }
            if name == "write_file" {
                Check::Ask(Action::WriteFile { new_file: !exists, path, content: s(args, "content").to_owned() })
            } else {
                Check::Ask(Action::EditFile {
                    path,
                    old_text: s(args, "old_text").to_owned(),
                    new_text: s(args, "new_text").to_owned(),
                })
            }
        }
        "run_command" => {
            let command = s(args, "command").trim();
            if command.is_empty() {
                return Check::Refuse("no command given".into());
            }
            let cwd = match command_cwd(ctx, args) {
                Ok(c) => c,
                Err(e) => return Check::Refuse(format!("{e:#}")),
            };
            let sandboxed = sandbox::kind() != sandbox::Kind::None;
            let destructive = sandbox::looks_destructive(command);
            let action = Action::RunCommand {
                command: command.to_owned(),
                network: ctx.access.network_for(&cwd),
                cwd,
                sandboxed,
                destructive,
            };
            check_command(mode, allow, action)
        }
        // A model may still call a tool it wasn't offered.
        "remember" | "forget" if mode == Mode::ReadOnly => {
            Check::Refuse("this chat is read-only, so your memory can't change".into())
        }
        _ => Check::Ready,
    }
}

fn check_command(mode: Mode, allow: &Allowances, action: Action) -> Check {
    match &action {
        Action::RunCommand { sandboxed: false, .. } if mode == Mode::ReadOnly => {
            Check::Refuse("Commands need a sandbox in a read-only chat. Use the file and library tools instead.".into())
        }
        Action::RunCommand { sandboxed: true, destructive: false, .. } if mode == Mode::Auto || allow.commands => {
            Check::Ready
        }
        _ => Check::Ask(action),
    }
}

fn command_cwd(ctx: &Ctx<'_>, args: &Value) -> Result<PathBuf> {
    let cwd = s(args, "cwd");
    if cwd.is_empty() {
        return Ok(ctx.workdir.to_owned());
    }
    let path = ctx.access.check_read(ctx.workdir, cwd)?;
    if !path.is_dir() {
        bail!("{} isn't a folder", full(&path));
    }
    Ok(path)
}

pub async fn run(ctx: &mut Ctx<'_>, name: &str, args: &Value) -> Outcome {
    let result = match name {
        "search_library" => search_library(ctx, args),
        "read_passage" => read_passage(ctx, args),
        "list_files" => list_files(ctx, args),
        "read_file" => read_file(ctx, args),
        "grep" => grep(ctx, args),
        "write_file" => write_file(ctx, args),
        "edit_file" => edit_file(ctx, args),
        "run_command" => run_command(ctx, args).await,
        "remember" => remember(ctx, args),
        "forget" => forget(ctx, args),
        other => Err(anyhow::anyhow!("there's no tool called {other}")),
    };
    result.unwrap_or_else(|e| Outcome::err(format!("{e:#}")))
}

fn search_library(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let query = s(args, "query");
    let library = Some(s(args, "library")).filter(|l| !l.is_empty());
    let hits = ctx.libs.search(query, library, 8)?;
    if hits.is_empty() {
        return Ok(Outcome::ok(
            "No results. Try different or fewer keywords.".into(),
            format!("No results for \"{query}\""),
        ));
    }
    let mut text = String::new();
    for h in &hits {
        ctx.known.insert(h.id.clone());
        let heading =
            if h.heading.is_empty() || h.heading == h.title { String::new() } else { format!(" › {}", h.heading) };
        text.push_str(&format!("[{}] {}{heading} ({})\n{}\n\n", h.id, h.title, h.library, h.snippet));
    }
    let titles: Vec<&str> = hits.iter().take(3).map(|h| h.title.as_str()).collect();
    let mut out = Outcome::ok(text.trim_end().to_owned(), format!("{} results: {}", hits.len(), titles.join("; ")));
    out.seen = hits
        .iter()
        .map(|h| SourceRef {
            id: h.id.clone(),
            title: h.title.clone(),
            library: h.library.clone(),
            location: h.location.clone(),
            heading: h.heading.clone(),
            excerpt: h.snippet.clone(),
            ..Default::default()
        })
        .collect();
    Ok(out)
}

fn read_passage(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let id = args.get("id").map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).unwrap_or_default();
    let id = id.trim().trim_matches(['[', ']', '"']).to_owned();
    // Models sometimes open an id they never saw, then cite it.
    if !ctx.known.contains(&id) {
        bail!("no search result had the id {id:?}. Use an id from search_library's results.");
    }
    let Some(p) = ctx.libs.read(&id, 5000)? else { bail!("no passage with the id {id:?}") };
    let mut text = format!("{} ({})\n{}\n\n{}", p.title, p.library, p.location, p.text);
    if let Some(next) = &p.next_id {
        ctx.known.insert(next.clone());
        text.push_str(&format!("\n\n[More of this document: read_passage(id=\"{next}\")]"));
    }
    if let Some(l) = p.license.as_deref().filter(|l| !l.is_empty()) {
        text.push_str(&format!("\n[License: {l}]"));
    }
    let source = SourceRef {
        id: p.id.clone(),
        title: p.title.clone(),
        library: p.library.clone(),
        location: p.location.clone(),
        excerpt: p.text.clone(),
        span: p.ids.clone(),
        ..Default::default()
    };
    Ok(Outcome {
        text,
        summary: format!("{} ({})", p.title, p.library),
        ok: true,
        source: Some(source),
        ..Default::default()
    })
}

fn list_files(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let base = match s(args, "path") {
        "" => ctx.workdir.to_owned(),
        p => ctx.access.check_read(ctx.workdir, p)?,
    };
    if !base.is_dir() {
        bail!("{} isn't a folder", full(&base));
    }
    let pattern = s(args, "pattern");
    let mut lines = Vec::new();
    let limit = 300;
    let mut more = 0;
    if pattern.is_empty() {
        let mut entries: Vec<_> = std::fs::read_dir(&base)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if lines.len() >= limit {
                more += 1;
                continue;
            }
            let meta = e.metadata();
            if meta.as_ref().is_ok_and(|m| m.is_dir()) {
                lines.push(format!("{name}/"));
            } else {
                let size = meta.map(|m| m.len()).unwrap_or(0);
                lines.push(format!("{name}  ({})", human_size(size)));
            }
        }
    } else {
        let glob = globset::GlobBuilder::new(pattern).literal_separator(false).build()?.compile_matcher();
        for e in ignore::WalkBuilder::new(&base).hidden(false).build().flatten() {
            let Ok(rel) = e.path().strip_prefix(&base) else { continue };
            if rel.as_os_str().is_empty()
                || !(glob.is_match(rel) || e.file_name().to_str().is_some_and(|n| glob.is_match(n)))
            {
                continue;
            }
            if lines.len() >= limit {
                more += 1;
                continue;
            }
            let dir = if e.file_type().is_some_and(|t| t.is_dir()) { "/" } else { "" };
            lines.push(format!("{}{dir}", rel.display()));
        }
    }
    let n = lines.len() + more;
    let mut text = format!("{}:\n{}", full(&base), lines.join("\n"));
    if lines.is_empty() {
        text = format!("{}: nothing {}", full(&base), if pattern.is_empty() { "here" } else { "matches" });
    }
    if more > 0 {
        text.push_str(&format!("\n… and {more} more"));
    }
    Ok(Outcome::ok(text, format!("{n} entries in {}", display(&base))))
}

fn human_size(bytes: u64) -> String {
    match bytes {
        b if b < 1024 => format!("{b} B"),
        b if b < 1024 * 1024 => format!("{:.1} KB", b as f64 / 1024.0),
        b if b < 1024 * 1024 * 1024 => format!("{:.1} MB", b as f64 / 1048576.0),
        b => format!("{:.1} GB", b as f64 / 1073741824.0),
    }
}

fn read_file(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let path = ctx.access.check_read(ctx.workdir, s(args, "path"))?;
    if path.is_dir() {
        bail!("{} is a folder; use list_files", full(&path));
    }
    let text = match extract::kind(&path) {
        Some(extract::Kind::Pdf | extract::Kind::Docx | extract::Kind::Epub | extract::Kind::Html) => {
            extract::extract(&path)?.text
        }
        _ => {
            let bytes = std::fs::read(&path)?;
            if bytes.iter().take(8192).any(|&b| b == 0) {
                bail!("{} is a binary file", full(&path));
            }
            String::from_utf8_lossy(&bytes).to_string()
        }
    };
    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(1).max(1) as usize;
    let limit =
        args.get("limit").and_then(Value::as_u64).map_or(READ_LINES_DEFAULT, |l| l as usize).clamp(1, READ_LINES_MAX);
    let total = text.lines().count();
    let mut out = String::new();
    // The lines shown, without their numbers: an answer drawn from them is traced back to the file.
    let mut shown = String::new();
    for (i, line) in text.lines().enumerate().skip(offset - 1).take(limit) {
        let line: String = if line.chars().count() > 2000 {
            line.chars().take(2000).collect::<String>() + "…"
        } else {
            line.to_owned()
        };
        out.push_str(&format!("{:>5}\t{line}\n", i + 1));
        shown.push_str(&line);
        shown.push('\n');
        if out.len() > MAX_RESULT_CHARS {
            out.push_str("[… cut: read on with offset]\n");
            break;
        }
    }
    let shown_to = (offset - 1 + limit).min(total);
    if total == 0 {
        out = "(empty file)".into();
    } else if offset > total {
        out = format!("(the file has only {total} lines)");
    } else if shown_to < total {
        out.push_str(&format!("[lines {offset}-{shown_to} of {total}; read more with offset={}]", shown_to + 1));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let source = SourceRef {
        id: String::new(),
        title: name,
        library: String::new(),
        location: path.to_string_lossy().to_string(),
        heading: String::new(),
        excerpt: shown,
        ..Default::default()
    };
    Ok(Outcome {
        text: out,
        summary: format!("{} ({total} lines)", display(&path)),
        ok: true,
        source: Some(source),
        ..Default::default()
    })
}

fn grep(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let base = match s(args, "path") {
        "" => ctx.workdir.to_owned(),
        p => ctx.access.check_read(ctx.workdir, p)?,
    };
    let re = regex::RegexBuilder::new(s(args, "pattern"))
        .case_insensitive(args.get("ignore_case").and_then(Value::as_bool).unwrap_or(false))
        .size_limit(1 << 20)
        .build()?;
    let glob = match s(args, "glob") {
        "" => None,
        g => Some(globset::Glob::new(g)?.compile_matcher()),
    };
    let mut out = Vec::new();
    let mut files = 0;
    let limit = 200;
    'walk: for e in ignore::WalkBuilder::new(&base).build().flatten() {
        if !e.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if let Some(g) = &glob
            && !e.file_name().to_str().is_some_and(|n| g.is_match(n))
            && !g.is_match(e.path())
        {
            continue;
        }
        let Ok(bytes) = std::fs::read(e.path()) else { continue };
        if bytes.len() > 20 * 1024 * 1024 || bytes.iter().take(8192).any(|&b| b == 0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut hit = false;
        for (i, line) in text.lines().enumerate() {
            if re.is_match(line) {
                hit = true;
                let line: String = line.trim().chars().take(300).collect();
                let rel = e.path().strip_prefix(&base).unwrap_or(e.path());
                let shown = if rel.as_os_str().is_empty() { e.path() } else { rel };
                out.push(format!("{}:{}: {line}", shown.display(), i + 1));
                if out.len() >= limit {
                    break 'walk;
                }
            }
        }
        files += hit as usize;
    }
    let summary = format!("{} matches in {files} files", out.len());
    if out.is_empty() {
        return Ok(Outcome::ok("No matches.".into(), summary));
    }
    let mut text = out.join("\n");
    if out.len() >= limit {
        text.push_str("\n[stopped at 200 matches: narrow the search]");
    }
    Ok(Outcome::ok(text, summary))
}

// If the final journal append failed, report the successful write to both the model
// and the user. Retrying an edit could apply it twice.
fn saved_change(mut out: Outcome, change: Option<u64>) -> Outcome {
    out.change = change;
    if change.is_none() {
        out.text.push_str(" Saved, but undo history could not be updated. Do not repeat this change.");
        out.summary.push_str(" (saved without undo)");
    }
    out
}

fn write_file(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let path = ctx.access.check_write(ctx.workdir, s(args, "path"))?;
    let content = s(args, "content");
    let before = if write_target_exists(&path)? {
        Some(fsutil::read_regular_file(&path).with_context(|| format!("reading {} for undo", full(&path)))?)
    } else {
        None
    };
    let change = ctx.undo.write_file(ctx.chat_id, &path, before.as_deref(), content.as_bytes())?;
    let lines = content.lines().count();
    let what = if before.is_some() { "Replaced" } else { "Created" };
    let out = Outcome::ok(
        format!("{what} {} ({lines} lines).", full(&path)),
        format!("{what} {} ({lines} lines)", display(&path)),
    );
    Ok(saved_change(Outcome { file: Some(path), ..out }, change))
}

fn edit_file(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let path = ctx.access.check_write(ctx.workdir, s(args, "path"))?;
    let old_text = s(args, "old_text");
    let new_text = s(args, "new_text");
    if old_text.is_empty() {
        bail!("old_text is empty; use write_file to create a file");
    }
    if !write_target_exists(&path)? {
        bail!("{} doesn't exist", full(&path));
    }
    let before = fsutil::read_regular_file(&path).with_context(|| format!("reading {}", full(&path)))?;
    let text = String::from_utf8(before.clone()).map_err(|_| anyhow::anyhow!("{} isn't a text file", full(&path)))?;
    let count = text.matches(old_text).count();
    let replace_all = args.get("replace_all").and_then(Value::as_bool).unwrap_or(false);
    if count == 0 {
        let hint = if text.contains(old_text.trim()) { " (check spaces and line breaks)" } else { "" };
        bail!("old_text isn't in {}{hint}. Read the file again and copy the text exactly.", full(&path));
    }
    if count > 1 && !replace_all {
        bail!(
            "old_text appears {count} times in {}: include more of the text around it, or set replace_all",
            full(&path)
        );
    }
    let after = if replace_all { text.replace(old_text, new_text) } else { text.replacen(old_text, new_text, 1) };
    let change = ctx.undo.write_file(ctx.chat_id, &path, Some(&before), after.as_bytes())?;
    let n = if replace_all { count } else { 1 };
    let out = Outcome::ok(
        format!("Edited {} ({n} replacement{}).", full(&path), if n == 1 { "" } else { "s" }),
        format!("Edited {}", display(&path)),
    );
    Ok(saved_change(Outcome { file: Some(path), ..out }, change))
}

fn command_timeout(limit: u64, args: &Value) -> u64 {
    let limit = limit.clamp(1, 3600);
    args.get("timeout").and_then(Value::as_u64).unwrap_or(limit).clamp(1, limit)
}

async fn run_command(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let command = s(args, "command");
    let cwd = command_cwd(ctx, args)?;
    let timeout = command_timeout(ctx.command_timeout, args);
    let tmp = ctx.ws.state_dir().join("tmp").join(ctx.chat_id);
    let policy = ctx.access.sandbox_policy(&cwd, tmp, ctx.ws.sandbox_home());
    let out = sandbox::run(&policy, command, &cwd, Duration::from_secs(timeout), ctx.cancel).await?;
    let mut text = fsutil::clip_middle(out.text.trim_end(), COMMAND_OUTPUT_CHARS);
    if out.dropped > 0 {
        text.push_str(&format!("\n[{} more bytes of output not kept]", out.dropped));
    }
    let status = if out.timed_out {
        format!("stopped after {timeout} seconds")
    } else if out.cancelled {
        "stopped by the person".to_owned()
    } else {
        match out.exit_code {
            Some(0) => "exit code 0".to_owned(),
            Some(c) => format!("exit code {c}"),
            None => "killed".to_owned(),
        }
    };
    let body = if text.is_empty() { "(no output)".to_owned() } else { text };
    let ok = out.exit_code == Some(0);
    Ok(Outcome { text: format!("{status}\n{body}"), summary: status, ok, ..Default::default() })
}

fn remember(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let note = s(args, "note").trim();
    if note.is_empty() {
        bail!("no note given");
    }
    let added = crate::memory::remember(&ctx.ws.memory_path(), note)?;
    Ok(if added {
        Outcome::ok("Saved.".into(), format!("Remembered: {note}"))
    } else {
        Outcome::ok("Already in your notes.".into(), "Already remembered".into())
    })
}

fn forget(ctx: &mut Ctx<'_>, args: &Value) -> Result<Outcome> {
    let removed = crate::memory::forget(&ctx.ws.memory_path(), s(args, "note"))?;
    Ok(if removed.is_empty() {
        Outcome::ok("No note matched.".into(), "Nothing to forget".into())
    } else {
        Outcome::ok(format!("Removed: {}", removed.join("; ")), format!("Forgot: {}", removed.join("; ")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(defs: &[Value]) -> Vec<&str> {
        defs.iter().filter_map(|d| d["function"]["name"].as_str()).collect()
    }

    #[test]
    fn a_command_can_only_shorten_its_time_limit() {
        assert_eq!(command_timeout(120, &json!({})), 120);
        assert_eq!(command_timeout(120, &json!({"timeout": 30})), 30);
        assert_eq!(command_timeout(120, &json!({"timeout": 600})), 120);
        assert_eq!(command_timeout(0, &json!({})), 1);
    }

    #[test]
    fn command_approval_requires_the_right_sandbox() {
        let allowed = Allowances { commands: true, writes: false };
        let command = |sandboxed, destructive| Action::RunCommand {
            command: "echo hello".into(),
            cwd: PathBuf::new(),
            network: false,
            sandboxed,
            destructive,
        };
        assert!(matches!(check_command(Mode::ReadOnly, &allowed, command(false, false)), Check::Refuse(_)));
        for mode in [Mode::Auto, Mode::Ask] {
            assert!(matches!(check_command(mode, &allowed, command(false, false)), Check::Ask(_)));
            assert!(matches!(check_command(mode, &allowed, command(true, true)), Check::Ask(_)));
            assert!(matches!(check_command(mode, &allowed, command(true, false)), Check::Ready));
        }
        assert!(matches!(check_command(Mode::ReadOnly, &Allowances::default(), command(true, false)), Check::Ask(_)));
        assert_eq!(
            names(&definitions(true, Mode::ReadOnly)).contains(&"run_command"),
            sandbox::kind() != sandbox::Kind::None
        );
    }

    #[test]
    fn read_only_chats_cant_change_files_or_memory() {
        assert!(names(&definitions(true, Mode::Ask)).contains(&"remember"));
        let defs = definitions(true, Mode::ReadOnly);
        let ro = names(&defs);
        for gone in ["write_file", "edit_file", "remember", "forget"] {
            assert!(!ro.contains(&gone), "{gone} is offered in a read-only chat");
        }
        assert!(ro.contains(&"read_file") && ro.contains(&"search_library"));

        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let undo = Undo::new(&ws.state_dir());
        let cancel = CancellationToken::new();
        let mut known = BTreeSet::new();
        let note = json!({"note": "Has two cats."});
        for (mode, refused) in [(Mode::Ask, false), (Mode::ReadOnly, true)] {
            let access = Access::new(&ws, &[], mode).unwrap();
            let ctx = Ctx {
                ws: &ws,
                access: &access,
                libs: &libs,
                undo: &undo,
                chat_id: "t",
                workdir: &ws.root,
                known: &mut known,
                command_timeout: 10,
                cancel: &cancel,
            };
            for tool in ["remember", "forget"] {
                let got = matches!(check(&ctx, tool, &note, &Allowances::default()), Check::Refuse(_));
                assert_eq!(got, refused, "{tool} in {mode:?}");
            }
        }
    }

    #[test]
    fn checks_file_targets_before_approval_and_can_undo_both_tools() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let access = Access::new(&ws, &[], Mode::Ask).unwrap();
        let undo = Undo::new(&ws.state_dir());
        let workdir = ws.notes_dir();
        let mut ctx = Ctx {
            ws: &ws,
            access: &access,
            libs: &libs,
            undo: &undo,
            chat_id: "test",
            workdir: &workdir,
            known: &mut BTreeSet::new(),
            command_timeout: 10,
            cancel: &CancellationToken::new(),
        };
        let allowances = Allowances::default();
        for name in ["write_file", "edit_file"] {
            let folder = json!({"path": "."});
            assert!(matches!(check(&ctx, name, &folder, &allowances), Check::Refuse(_)));
        }
        let create = json!({"path": "note.txt", "content": "one"});
        assert!(matches!(
            check(&ctx, "write_file", &create, &allowances),
            Check::Ask(Action::WriteFile { new_file: true, .. })
        ));
        assert!(matches!(check(&ctx, "edit_file", &create, &allowances), Check::Refuse(_)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = workdir.join("note.txt");
            std::fs::write(&file, "keep").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
            if std::fs::File::open(&file).is_err() {
                assert!(write_file(&mut ctx, &create).is_err());
                assert!(undo.all().unwrap().is_empty());
            }
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep");
            std::fs::remove_file(file).unwrap();
        }
        let created = write_file(&mut ctx, &create).unwrap().change.unwrap();
        let edit = json!({"path":"note.txt","old_text":"one","new_text":"two"});
        let edited = edit_file(&mut ctx, &edit).unwrap().change.unwrap();
        let file = workdir.join("note.txt");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        undo.undo(edited).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
        undo.undo(created).unwrap();
        assert!(!file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn backup_read_rejects_links_and_pipes() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("sample");
        let link = dir.path().join("link");
        symlink(&target, &link).unwrap();
        assert!(write_target_exists(&link).is_err());
        std::fs::write(&target, "sample").unwrap();
        assert!(fsutil::read_regular_file(&link).is_err());
        let fifo = dir.path().join("pipe");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        // SAFETY: name is a valid NUL-terminated path in the temporary directory.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(write_target_exists(&fifo).is_err());
        assert!(fsutil::read_regular_file(&fifo).is_err());
    }

    #[test]
    fn successful_write_with_failed_journal_is_not_retried() {
        let out = saved_change(Outcome::ok("Edited".into(), "Edited".into()), None);
        assert!(out.ok && out.change.is_none());
        assert!(out.text.contains("Do not repeat"));
        assert!(out.summary.contains("without undo"));
    }
}
