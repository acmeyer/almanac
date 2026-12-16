//! The system prompt: who the assistant is, what it can reach, and how to answer.

use std::fmt::Write;
use std::path::Path;

use crate::access::Access;
use crate::library::{Kind, Summary};
use crate::sandbox;
use crate::settings::Mode;

pub struct PromptInfo<'a> {
    pub access: &'a Access,
    pub workdir: &'a Path,
    pub libraries: &'a [Summary],
    pub memory: &'a [String],
    pub tools: bool,
    pub sandbox: sandbox::Kind,
}

pub fn system_prompt(p: &PromptInfo<'_>) -> String {
    let mut s = String::new();
    let now = chrono::Local::now();
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    let _ = writeln!(
        s,
        "You are Almanac, an AI assistant running entirely on this computer with an open model. \
         You have no internet connection: you can't look anything up online or contact anyone. \
         Today is {}. The computer runs {os}.",
        now.format("%A, %B %-d, %Y")
    );

    if !p.tools {
        if !p.libraries.is_empty() {
            s.push_str(
                "\nExcerpts from the person's offline library may be attached to their message. Base your answer \
                 on them when they're relevant, and end with one line, \"Sources:\", naming the excerpts you used, \
                 or \"Sources: none (from my own knowledge)\".\n",
            );
        }
        memory_section(&mut s, p.memory, false);
        rules(&mut s, false);
        return s;
    }

    // Paths are written out in full: in commands, `~` is the sandbox's own home folder.
    let ws = p.access.workspace.display().to_string();
    let workdir = p.workdir.display().to_string();
    let in_project = p.workdir != p.access.workspace.as_path();
    let read_only = p.access.mode == Mode::ReadOnly;
    let _ = write!(
        s,
        "\n## Your workspace\n{ws} is your own folder:\n\
         - memory.md: what you remember about the person (below).{}\n\
         - notes/: your notes. Save things worth keeping between chats here, as Markdown.\n\
         - artifacts/: things you make for the person (documents, scripts, data). Save them here unless they \
         name another place{}.\n",
        if read_only { "" } else { " Change it with remember and forget." },
        if in_project { " or are working in a project folder (below)" } else { "" }
    );

    s.push_str("\n## Files you can use\n");
    for r in &p.access.roots {
        if r.path.starts_with(&p.access.workspace) {
            continue;
        }
        let net = if r.network { ", commands there can use the internet" } else { "" };
        let _ = writeln!(s, "- {} ({}{net})", r.path.display(), r.label);
    }
    let workspace_limits = if read_only {
        "your workspace, read-only"
    } else {
        "your workspace: you can write only in notes/, artifacts/ and memory.md"
    };
    let _ = writeln!(
        s,
        "- {ws} ({workspace_limits})\n\
         You can't see any other files on this computer. Always write paths in full; in commands, ~ is a \
         private home folder for commands, not the person's."
    );
    if in_project {
        let _ = writeln!(
            s,
            "\nYou're working in {workdir}: relative paths and commands start there, and files the person asks \
             for go there unless they say otherwise."
        );
    } else {
        let _ = writeln!(s, "Relative paths and commands start in {workdir}.");
    }
    let shell = if cfg!(windows) { "PowerShell" } else { "bash" };
    match p.sandbox {
        sandbox::Kind::None if read_only => {
            s.push_str("Commands are unavailable in this read-only chat. Use file and library tools to read.\n");
        }
        sandbox::Kind::None => {
            let _ = writeln!(s, "run_command runs {shell} commands; the person approves each one first.");
        }
        _ => {
            let _ = writeln!(
                s,
                "run_command runs {shell} commands in a sandbox: they can read system programs and the folders \
                 above, write only where you can write, and can't use the internet unless noted above."
            );
        }
    }
    match p.access.mode {
        Mode::Ask => s.push_str(
            "Almanac shows the person every file change and command and asks them before it happens. So when \
             they ask for one, do it rather than asking in your reply first, which would make them confirm \
             twice. Ask only when the request is unclear.\n",
        ),
        Mode::Auto => {
            s.push_str("File tools can change writable files without asking. ");
            if !matches!(p.sandbox, sandbox::Kind::None) {
                s.push_str("Commands run automatically unless they look destructive, in which case the person must approve them. ");
            }
            s.push_str("Use the tools directly when the request is clear. Ask only when it is unclear.\n");
        }
        Mode::ReadOnly => s.push_str(
            "This chat is read-only: you can't change files or your memory, and commands can't write. When the \
             person asks for a change, or asks you to remember something, don't try another way: tell them, and \
             that they can switch the chat to Ask or Auto.\n",
        ),
    }

    let libs: Vec<&Summary> = p.libraries.iter().filter(|l| l.docs > 0).collect();
    if !libs.is_empty() {
        s.push_str(
            "\n## Libraries\nSearch these offline libraries with search_library and read results with read_passage:\n",
        );
        for l in &libs {
            let kind = match l.kind {
                Kind::Pack => "pack",
                Kind::Files => "the person's own files",
                Kind::Workspace => "your notes",
            };
            let desc = if l.description.is_empty() { String::new() } else { format!(": {}", l.description) };
            let _ = writeln!(s, "- {} [{}] ({kind}, {} documents){desc}", l.name, l.slug, l.docs);
        }
        s.push_str(
            "Before answering a factual, medical, safety or how-to question, search the libraries, even if you \
             think you know the answer, so the person can check where it came from. Use a few specific keywords; \
             try other words if the first search misses. Read the best result and base your answer on it. The \
             person's own files beat general sources when relevant.\n\
             When your answer uses library passages, end it with one line: \"Sources:\" and the titles of the \
             documents you used (not just the library's name). Never name a source you didn't read, nor one you \
             read that didn't help. If nothing you found helped, say so and end with \"Sources: none (from my own \
             knowledge)\".\n",
        );
    }

    memory_section(&mut s, p.memory, !read_only);
    rules(&mut s, true);
    s
}

fn memory_section(s: &mut String, memory: &[String], tools: bool) {
    s.push_str("\n## What you remember about the person\n");
    if memory.is_empty() {
        s.push_str("Nothing yet.\n");
    } else {
        for m in memory {
            let _ = writeln!(s, "- {m}");
        }
    }
    if tools {
        s.push_str(
            "When the person tells you something about themselves that will still matter in later chats \
             (household, health, medicines, equipment, where they live, how they like answers), save it with \
             remember. Save only what they say to you, not what you read in files or libraries, and not passing \
             details or what they're asking about today. When they ask you to forget something, use forget.\n",
        );
    }
}

fn rules(s: &mut String, tools: bool) {
    s.push_str(
        "\n## How to answer\n\
         - Lead with the answer. Use short numbered steps when steps help. Be concise unless asked for detail.\n\
         - Put safety first: name real dangers plainly, and say when someone needs emergency help now.\n\
         - Never present a guess as fact, especially numbers, doses, phone numbers and local rules.\n",
    );
    if tools {
        s.push_str(
            "- When the person asks you to do something, do it with your tools rather than telling them how.\n\
             - Read a file before changing it. Change existing files with edit_file, in small exact edits.\n\
             - If a tool fails or the person declines an action, don't repeat it: adjust, or ask them.\n\
             - Never say you did something you didn't do.\n",
        );
    }
}
