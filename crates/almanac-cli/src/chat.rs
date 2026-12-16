//! Chatting in the terminal: starting the engine, the prompt loop, and showing the agent's work.

use std::path::PathBuf;
use std::time::Instant;

use almanac_core::access::Access;
use almanac_core::agent::{Action, Agent, Decision, Event, TurnStats};
use almanac_core::chats::Chat;
use almanac_core::engine::{Engine, EngineOptions};
use almanac_core::fsutil::display;
use almanac_core::library::Libraries;
use almanac_core::settings::{Grant, Mode};
use almanac_core::{Workspace, models, sandbox};
use anyhow::{Context, Result};
use rustyline::DefaultEditor;
use rustyline::error::ReadlineError;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::term::{self, bold, cyan, dim, green, red, yellow};

#[derive(Debug, Clone, Default, clap::Args)]
pub struct ChatOptions {
    /// Model to use: a name from the models folder, or a path to a .gguf file.
    #[arg(long, short)]
    pub model: Option<String>,
    /// ask (approve changes and commands), auto, or read-only.
    #[arg(long)]
    pub mode: Option<Mode>,
    /// Work in this folder: relative paths and commands start here, and it is granted
    /// read-write for this chat.
    #[arg(long, short = 'C')]
    pub dir: Option<PathBuf>,
    /// Let the assistant read this folder during this chat (repeatable).
    #[arg(long, value_name = "PATH")]
    pub grant: Vec<PathBuf>,
    /// Let the assistant read and change this folder during this chat (repeatable).
    #[arg(long, value_name = "PATH")]
    pub grant_write: Vec<PathBuf>,
    /// Search only these libraries (repeatable; default: all).
    #[arg(long, short)]
    pub library: Vec<String>,
    /// Show the model's reasoning as it thinks.
    #[arg(long)]
    pub show_thinking: bool,
    /// Continue a saved chat (its id, or "last").
    #[arg(long, short)]
    pub resume: Option<String>,
}

pub struct Session {
    pub agent: Agent,
    pub chat: Chat,
    _engine: Engine,
    show_thinking: bool,
}

impl Session {
    pub async fn start(ws: Workspace, opts: &ChatOptions) -> Result<Session> {
        let model = models::resolve(&ws, opts.model.as_deref().unwrap_or(""))?;
        let mut chat = match opts.resume.as_deref() {
            Some("last") => {
                let last = almanac_core::chats::list(&ws).into_iter().next().context("no saved chats yet")?;
                Chat::load(&ws, &last.id)?
            }
            Some(id) => Chat::load(&ws, id)?,
            None => Chat::new(&model.name),
        };
        if let Some(dir) = &opts.dir {
            let real = dunce::canonicalize(dir).with_context(|| format!("{} doesn't exist", dir.display()))?;
            push_grant(&mut chat.grants, &real, true)?;
            chat.workdir = Some(real);
        }
        for g in &opts.grant {
            let real = dunce::canonicalize(g).with_context(|| format!("{} doesn't exist", g.display()))?;
            push_grant(&mut chat.grants, &real, false)?;
        }
        for g in &opts.grant_write {
            let real = dunce::canonicalize(g).with_context(|| format!("{} doesn't exist", g.display()))?;
            push_grant(&mut chat.grants, &real, true)?;
        }
        let mode = opts.mode.unwrap_or(ws.settings.agent.mode);
        Access::new(&ws, &chat.grants, mode)?;
        let only = (!opts.library.is_empty()).then_some(opts.library.as_slice());
        let libs = Libraries::open(&ws, only)?;

        eprint!("{}", dim(&format!("Loading {} ({})…", model.name, term::size(model.bytes))));
        term::flush();
        let started = Instant::now();
        let engine_opts = EngineOptions::from_workspace(&ws, model);
        let engine = tokio::select! {
            e = Engine::start(engine_opts) => e,
            _ = tokio::signal::ctrl_c() => { eprintln!(); std::process::exit(130) }
        };
        let engine = match engine {
            Ok(e) => e,
            Err(e) => {
                eprintln!();
                return Err(e);
            }
        };
        eprintln!("{}", dim(&format!(" ready in {:.0}s", started.elapsed().as_secs_f64())));
        almanac_core::engine::stop_engines_on_exit_signals(false);
        if !engine.supports_tools() {
            eprintln!(
                "{}",
                yellow(
                    "This model can't use tools: it can answer from the libraries, but can't work with files or commands."
                )
            );
        }
        let agent = Agent::new(ws, engine.llm.clone(), engine.caps.clone(), engine.context, libs, mode);
        Ok(Session { agent, chat, _engine: engine, show_thinking: opts.show_thinking })
    }

    /// Runs one message through the agent, showing its work. Approvals are asked on the terminal
    /// (or refused, when there is none).
    pub async fn send(&mut self, input: &str, editor: Option<&mut DefaultEditor>) -> Result<TurnStats> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut view = View::new(self.show_thinking);
        let mut editor = editor;
        let turn = self.agent.turn(&mut self.chat, input, &tx, &cancel);
        tokio::pin!(turn);
        let result = loop {
            tokio::select! {
                r = &mut turn => break r,
                Some(ev) = rx.recv() => view.show(ev, editor.as_deref_mut(), &cancel),
                _ = tokio::signal::ctrl_c() => {
                    cancel.cancel();
                }
            }
        };
        while let Ok(ev) = rx.try_recv() {
            view.show(ev, editor.as_deref_mut(), &cancel);
        }
        view.end();
        let stats = result?;
        if stats.cancelled {
            println!("{}", dim("(stopped)"));
        } else if stats.cut_off {
            println!("{}", yellow("(the answer hit the length limit)"));
        }
        Ok(stats)
    }
}

fn push_grant(grants: &mut Vec<Grant>, path: &std::path::Path, write: bool) -> Result<()> {
    anyhow::ensure!(path.is_dir(), "{} isn't a folder", path.display());
    let p = path.to_string_lossy().to_string();
    if let Some(g) = grants.iter_mut().find(|g| g.path == p) {
        g.write |= write;
    } else {
        grants.push(Grant { path: p, write, network: false });
    }
    Ok(())
}

/// How the agent's events look in the terminal.
struct View {
    show_thinking: bool,
    thinking: bool,
    /// Text of the answer is being printed (vs. status lines).
    in_text: bool,
    last_char: char,
}

impl View {
    fn new(show_thinking: bool) -> View {
        View { show_thinking, thinking: false, in_text: false, last_char: '\n' }
    }

    fn stop_thinking(&mut self) {
        if self.thinking {
            if self.show_thinking {
                println!();
            } else {
                term::clear_line();
            }
            self.thinking = false;
        }
    }

    fn status_line(&mut self, line: String) {
        self.stop_thinking();
        if self.in_text && self.last_char != '\n' {
            println!();
        }
        self.in_text = false;
        println!("{line}");
        self.last_char = '\n';
    }

    fn show(&mut self, ev: Event, editor: Option<&mut DefaultEditor>, cancel: &CancellationToken) {
        match ev {
            Event::Reasoning(t) => {
                if !self.thinking {
                    self.thinking = true;
                    if self.in_text && self.last_char != '\n' {
                        println!();
                        self.in_text = false;
                    }
                    // A status that's erased when the answer starts, so only on a terminal.
                    if self.show_thinking || term::is_interactive() {
                        print!("{}", dim(if self.show_thinking { "Thinking: " } else { "Thinking…" }));
                    }
                }
                if self.show_thinking {
                    print!("{}", dim(&t));
                }
                term::flush();
            }
            Event::Text(t) => {
                self.stop_thinking();
                if !self.in_text {
                    self.in_text = true;
                }
                let t = if self.last_char == '\n' { t.trim_start_matches('\n').to_owned() } else { t };
                if let Some(c) = t.chars().last() {
                    self.last_char = c;
                }
                print!("{t}");
                term::flush();
            }
            Event::Retry(why) => self.status_line(dim(&format!("({why})"))),
            Event::ToolStart { summary, .. } => self.status_line(format!("{} {}", cyan("•"), summary)),
            Event::ToolEnd { ok, summary, .. } => {
                let line = if ok { dim(&format!("  └ {summary}")) } else { red(&format!("  └ {summary}")) };
                self.status_line(line);
            }
            Event::Notice(n) => self.status_line(dim(&n)),
            Event::Condensing => self.status_line(dim("(condensing the earlier part of this chat so it fits)")),
            Event::Condensed(Some(_)) => self.status_line(dim("(the model now sees a summary of the earlier part)")),
            Event::Condensed(None) => {}
            Event::Approval(req) => {
                self.stop_thinking();
                if self.in_text && self.last_char != '\n' {
                    println!();
                }
                self.in_text = false;
                self.last_char = '\n';
                let decision = ask_approval(&req.action, editor, cancel);
                let _ = req.reply.send(decision);
            }
        }
    }

    fn end(&mut self) {
        self.stop_thinking();
        if self.last_char != '\n' {
            println!();
        }
    }
}

fn ask_approval(action: &Action, editor: Option<&mut DefaultEditor>, cancel: &CancellationToken) -> Decision {
    let once_only =
        matches!(action, Action::RunCommand { sandboxed: false, .. } | Action::RunCommand { destructive: true, .. });
    let always = match action {
        Action::WriteFile { path, content, new_file } => {
            let verb = if *new_file { "Create" } else { "Replace" };
            println!(
                "{} {} {}",
                yellow("?"),
                bold(&format!("{verb} {}", display(path))),
                dim(&format!("({} lines)", content.lines().count()))
            );
            for line in content.lines().take(12) {
                println!("  {}", green(&format!("+ {line}")));
            }
            if content.lines().count() > 12 {
                println!("  {}", dim("…"));
            }
            "allow all file changes in this chat"
        }
        Action::EditFile { path, old_text, new_text } => {
            println!("{} {}", yellow("?"), bold(&format!("Edit {}", display(path))));
            for line in old_text.lines().take(10) {
                println!("  {}", red(&format!("- {line}")));
            }
            for line in new_text.lines().take(10) {
                println!("  {}", green(&format!("+ {line}")));
            }
            "allow all file changes in this chat"
        }
        Action::RunCommand { command, cwd, sandboxed, network, destructive } => {
            println!("{} {} {}", yellow("?"), bold("Run"), dim(&format!("in {}", display(cwd))));
            for line in command.lines() {
                println!("  {}", cyan(line));
            }
            let mut notes = Vec::new();
            if !sandboxed {
                notes.push(
                    "No sandbox. This command can access your files and the internet with your permissions.".to_owned(),
                );
            } else if *network {
                notes.push("sandboxed, with internet".to_owned());
            } else {
                notes.push("sandboxed, no internet".to_owned());
            }
            if *destructive {
                notes.push("it may delete or overwrite files".to_owned());
            }
            println!("  {}", dim(&notes.join("; ")));
            "allow all commands in this chat"
        }
    };
    let Some(editor) = editor else {
        println!("{}", dim("  (declined: no one to ask)"));
        return Decision::Deny(Some("There's no one at the terminal to approve this.".into()));
    };
    let choices =
        if once_only { "[y]es once / [n]o".to_owned() } else { format!("[y]es / [a]lways ({always}) / [n]o") };
    let prompt = format!("  {} ", dim(&format!("{choices}, or say what to do instead (default no):")));
    loop {
        match tokio::task::block_in_place(|| editor.readline(&prompt)) {
            Ok(line) => match approval_decision(&line, once_only) {
                Some(decision) => return decision,
                None => println!("This command needs a separate decision. Choose y or n."),
            },
            Err(ReadlineError::Interrupted) | Err(ReadlineError::Eof) => {
                cancel.cancel();
                return Decision::Deny(Some("stopped".into()));
            }
            Err(_) => return Decision::Deny(None),
        }
    }
}

/// None means the person asked for a choice that isn't offered. Ask again.
fn approval_decision(line: &str, once_only: bool) -> Option<Decision> {
    match line.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => Some(Decision::Once),
        "a" | "always" => (!once_only).then_some(Decision::Always),
        "n" | "no" | "" => Some(Decision::Deny(None)),
        _ => Some(Decision::Deny(Some(line.trim().to_owned()))),
    }
}

pub async fn interactive(ws: Workspace, opts: ChatOptions) -> Result<()> {
    let history = ws.state_dir().join("history.txt");
    let mut session = Session::start(ws, &opts).await?;
    let mut editor = DefaultEditor::new()?;
    let _ = editor.load_history(&history);
    let a = &session.agent;
    let mode = a.mode;
    let libs = a.libs.summaries().iter().filter(|l| l.docs > 0).count();
    let sandbox = match sandbox::kind() {
        sandbox::Kind::None if mode == Mode::ReadOnly => "commands disabled (no sandbox)",
        sandbox::Kind::None => "commands ask first (no sandbox)",
        _ => "commands sandboxed",
    };
    println!(
        "{}",
        dim(&format!(
            "Mode: {mode}  ·  {libs} {}  ·  {sandbox}  ·  /help for commands",
            if libs == 1 { "library" } else { "libraries" }
        ))
    );
    if !session.chat.messages.is_empty() {
        println!("{}", dim(&format!("Continuing \"{}\"", session.chat.title)));
    }
    loop {
        let line = match editor.readline(&format!("{} ", bold("›"))) {
            Ok(l) => l,
            Err(ReadlineError::Interrupted) => continue,
            Err(ReadlineError::Eof) => break,
            Err(e) => return Err(e.into()),
        };
        let input = line.trim();
        if input.is_empty() {
            continue;
        }
        let _ = editor.add_history_entry(input);
        let _ = editor.save_history(&history);
        if let Some(cmd) = input.strip_prefix('/') {
            if !slash_command(&mut session, cmd)? {
                break;
            }
            continue;
        }
        let first = session.chat.messages.is_empty();
        match session.send(input, Some(&mut editor)).await {
            Ok(stats) => {
                if stats.tokens_per_second > 0.0 {
                    println!("{}", dim(&format!("{:.0} tokens/s", stats.tokens_per_second)));
                }
            }
            Err(e) => println!("{}", red(&format!("Error: {e:#}"))),
        }
        println!();
        if first
            && session.chat.title == session.chat.provisional_title()
            && let Some(title) = session.agent.make_title(&session.chat).await
        {
            session.chat.title = title;
            let _ = session.chat.save(&session.agent.ws);
        }
    }
    Ok(())
}

/// Handles a /command in a chat. Returns false to end the chat.
fn slash_command(session: &mut Session, cmd: &str) -> Result<bool> {
    let (name, arg) = cmd.split_once(' ').map(|(a, b)| (a, b.trim())).unwrap_or((cmd, ""));
    match name {
        "exit" | "quit" | "q" => return Ok(false),
        "help" => println!(
            "{}",
            dim(
                "/new       start a new chat\n/mode M    ask, auto or read-only\n/undo      undo the last file change in this chat\n/memory    show what Almanac remembers\n/prompt    show the system prompt\n/exit      leave (or Ctrl-D)\nCtrl-C stops an answer."
            )
        ),
        "new" => {
            session.chat = Chat::new(&session.chat.model);
            session.agent.allow = Default::default();
            println!("{}", dim("New chat."));
        }
        "mode" => match arg.parse::<Mode>() {
            Ok(m) => {
                if let Err(e) = Access::new(&session.agent.ws, &session.chat.grants, m) {
                    println!("{}", red(&format!("{e:#}")));
                    return Ok(true);
                }
                if session.agent.mode != m {
                    session.agent.allow = Default::default();
                }
                session.agent.mode = m;
                println!("{}", dim(&format!("Mode: {m}")));
            }
            Err(e) => println!("{}", red(&e.to_string())),
        },
        "undo" => match session.agent.undo.last(Some(&session.chat.id))? {
            Some(change) => match session.agent.undo.undo(change.id) {
                Ok(c) => println!("{}", green(&format!("Undid the change to {}", display(&c.path)))),
                Err(e) => println!("{}", red(&format!("{e:#}"))),
            },
            None => println!("{}", dim("No file changes to undo in this chat.")),
        },
        "memory" => {
            let notes = almanac_core::memory::notes(&session.agent.ws.memory_path());
            if notes.is_empty() {
                println!("{}", dim("Nothing remembered yet."));
            }
            for n in notes {
                println!("- {n}");
            }
        }
        "prompt" => println!("{}", dim(&session.agent.system_prompt(&session.chat)?)),
        other => println!("{}", red(&format!("Unknown command /{other}. Try /help."))),
    }
    Ok(true)
}

/// Answers one message and exits.
pub async fn ask(ws: Workspace, opts: ChatOptions, question: String) -> Result<()> {
    let mut session = Session::start(ws, &opts).await?;
    let mut editor = if term::is_interactive() { Some(DefaultEditor::new()?) } else { None };
    session.send(&question, editor.as_mut()).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_choices_default_to_no_and_respect_once_only() {
        for once in [true, false] {
            for input in ["", "  ", "N", "no"] {
                assert!(matches!(approval_decision(input, once), Some(Decision::Deny(None))));
            }
            assert!(matches!(approval_decision(" YES ", once), Some(Decision::Once)));
            assert!(
                matches!(approval_decision(" Use Notes ", once), Some(Decision::Deny(Some(s))) if s == "Use Notes")
            );
        }
        for input in ["a", "Always"] {
            assert!(approval_decision(input, true).is_none());
            assert!(matches!(approval_decision(input, false), Some(Decision::Always)));
        }
    }
}
