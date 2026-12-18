//! Saved conversations: `chats/<id>.json`, one file per chat.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

use crate::agent::tools::SourceRef;
use crate::attachments::Attachment;
use crate::fsutil;
use crate::llm::Message;
use crate::settings::Grant;
use crate::workspace::Workspace;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub created: String,
    #[serde(default)]
    pub model: String,
    /// The folder relative paths and commands start in.
    #[serde(default)]
    pub workdir: Option<PathBuf>,
    /// Folders granted for this chat only.
    #[serde(default)]
    pub grants: Vec<Grant>,
    /// Passage ids the model has been shown, so it can only open ones it really saw.
    #[serde(default)]
    pub known_passages: BTreeSet<String>,
    /// The conversation, without the system prompt (rebuilt each turn).
    pub messages: Vec<Message>,
    /// How each tool call went, by call id, for showing the chat again later.
    #[serde(default)]
    pub tool_results: BTreeMap<String, ToolResult>,
    /// Answers as they were shown (Sources line checked), by message index, for showing again.
    #[serde(default)]
    pub shown: BTreeMap<usize, Shown>,
    /// Tokens of the model's context the chat filled after its last turn.
    #[serde(default)]
    pub context_used: u32,
    /// The earlier part of the chat, condensed: the model sees its summary instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condensed: Option<Condensed>,
    /// Files and photos attached to the person's messages, by message index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attachments: BTreeMap<usize, Vec<Attachment>>,
}

/// The model sees `summary` in place of the messages before `upto` (see `agent::condense`).
/// They're still shown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Condensed {
    pub upto: usize,
    pub summary: String,
}

/// An answer as it was shown, and the documents its Sources line names.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shown {
    pub text: String,
    #[serde(default)]
    pub sources: Vec<SourceRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolResult {
    pub ok: bool,
    /// The line shown to the person.
    pub summary: String,
    /// The file change it made, in the undo history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<u64>,
    /// The file it wrote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<PathBuf>,
}

/// A chat as the person sees it: what they said, and what the assistant did and said.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    User {
        text: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
    },
    Reasoning {
        text: String,
    },
    Text {
        text: String,
        /// The documents its Sources line names, to open from it.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        sources: Vec<SourceRef>,
    },
    Tool {
        id: String,
        name: String,
        summary: String,
        ok: Option<bool>,
        result: String,
        change: Option<u64>,
        /// The file it wrote, to open from the chat.
        file: Option<PathBuf>,
    },
    /// The model sees a summary of the chat before this point instead of it.
    Condensed {
        summary: String,
    },
}

/// Marks library excerpts attached to a question for models without tools; not shown again.
pub const EXCERPTS_MARK: &str = "\n\nLibrary excerpts:\n\n";
/// Marks what's said about the files attached to a message (see `attachments::describe`).
pub const ATTACHMENTS_MARK: &str = "\n\n[Attached files]\n";
/// Added to an answer that was stopped.
pub const STOPPED_MARK: &str = " [stopped]";
/// What a chat with no title and nothing said yet is called.
pub const UNTITLED: &str = "Untitled chat";

/// What the person wrote in a message, without the attachments and excerpts added to it.
pub fn said(text: &str) -> &str {
    let end = [ATTACHMENTS_MARK, EXCERPTS_MARK].iter().filter_map(|m| text.find(m)).min().unwrap_or(text.len());
    &text[..end]
}

impl Chat {
    pub fn new(model: &str) -> Chat {
        let now = chrono::Local::now();
        let suffix: u16 = rand::random();
        Chat {
            id: format!("{}-{suffix:04x}", now.format("%Y-%m-%d-%H%M%S")),
            title: String::new(),
            created: now.format("%Y-%m-%d %H:%M").to_string(),
            model: model.to_owned(),
            workdir: None,
            grants: Vec::new(),
            known_passages: BTreeSet::new(),
            messages: Vec::new(),
            tool_results: BTreeMap::new(),
            shown: BTreeMap::new(),
            context_used: 0,
            condensed: None,
            attachments: BTreeMap::new(),
        }
    }

    /// Where the messages the model sees start, after the condensed part (if any).
    pub fn condensed_upto(&self) -> usize {
        self.condensed.as_ref().map_or(0, |c| c.upto.min(self.messages.len()))
    }

    /// The chat as the person sees it.
    pub fn transcript(&self) -> Vec<Item> {
        let mut items = Vec::new();
        let condensed = self.condensed.as_ref().filter(|c| c.upto > 0);
        let divider = || Item::Condensed { summary: condensed.map(|c| c.summary.clone()).unwrap_or_default() };
        for (i, m) in self.messages.iter().enumerate() {
            if condensed.is_some_and(|c| c.upto == i) {
                items.push(divider());
            }
            match m.role.as_str() {
                "user" => items.push(Item::User {
                    text: said(m.text()).to_owned(),
                    attachments: self.attachments.get(&i).cloned().unwrap_or_default(),
                }),
                "assistant" => {
                    if let Some(r) = m.reasoning_content.as_deref().filter(|r| !r.trim().is_empty()) {
                        items.push(Item::Reasoning { text: r.to_owned() });
                    }
                    if let Some(shown) = self.shown.get(&i) {
                        items.push(Item::Text { text: shown.text.clone(), sources: shown.sources.clone() });
                    } else if !m.text().trim().is_empty() {
                        items.push(Item::Text { text: m.text().to_owned(), sources: Vec::new() });
                    }
                    for call in &m.tool_calls {
                        let name = call.function.name.clone();
                        let summary = crate::agent::tools::describe(&name, &call.args());
                        let result = self.tool_results.get(&call.id);
                        items.push(Item::Tool {
                            id: call.id.clone(),
                            name,
                            summary,
                            ok: result.map(|r| r.ok),
                            result: result.map(|r| r.summary.clone()).unwrap_or_default(),
                            change: result.and_then(|r| r.change),
                            file: result.and_then(|r| r.file.clone()),
                        });
                    }
                }
                _ => {}
            }
        }
        if condensed.is_some_and(|c| c.upto >= self.messages.len()) {
            items.push(divider());
        }
        items
    }

    pub fn path(&self, ws: &Workspace) -> PathBuf {
        ws.chats_dir().join(format!("{}.json", self.id))
    }

    pub fn save(&self, ws: &Workspace) -> Result<()> {
        fsutil::write_atomic(&self.path(ws), serde_json::to_string_pretty(self)?.as_bytes())
    }

    pub fn load(ws: &Workspace, id: &str) -> Result<Chat> {
        let text = std::fs::read_to_string(saved(ws, id)?).with_context(|| format!("no chat {id}"))?;
        Ok(serde_json::from_str(&text)?)
    }

    /// What the chat is called: its title, or until it has one, the start of its first message.
    pub fn display_title(&self) -> String {
        let title = self.title.trim();
        if !title.is_empty() {
            return title.to_owned();
        }
        let provisional = self.provisional_title();
        if provisional.trim().is_empty() { UNTITLED.to_owned() } else { provisional }
    }

    /// The chat as Markdown, as the person saw it, to read outside Almanac. `exported` is when,
    /// as YYYY-MM-DD HH:MM. Keep the format steady: other apps may read what people export.
    pub fn to_markdown(&self, exported: &str) -> String {
        let mut blocks = vec![format!("# {}", one_line(&self.display_title()))];
        let mut about = format!("Started {}", self.created);
        if !self.model.is_empty() {
            about.push_str(&format!(" · Model: {}", self.model));
        }
        about.push_str(&format!(" · Exported from Almanac {exported}"));
        blocks.push(about);
        // All the steps and answers between two of the person's messages go under one heading.
        let mut answering = false;
        let almanac = |blocks: &mut Vec<String>, answering: &mut bool| {
            if !std::mem::replace(answering, true) {
                blocks.push("## Almanac".into());
            }
        };
        for item in self.transcript() {
            match item {
                Item::User { text, attachments } => {
                    blocks.push("## You".into());
                    answering = false;
                    push_text(&mut blocks, &text);
                    if !attachments.is_empty() {
                        let names: Vec<&str> = attachments.iter().map(|a| a.name.as_str()).collect();
                        blocks.push(format!("Attached: {}", names.join(", ")));
                    }
                }
                Item::Reasoning { text } => {
                    almanac(&mut blocks, &mut answering);
                    let mut quote = String::new();
                    for (i, line) in text.trim().lines().enumerate() {
                        let line = line.trim_end();
                        if i > 0 {
                            quote.push('\n');
                        }
                        // A blank line stays in the quote, without a trailing space.
                        quote.push_str(match (i, line.is_empty()) {
                            (0, _) => "> Thinking: ",
                            (_, true) => ">",
                            _ => "> ",
                        });
                        quote.push_str(line);
                    }
                    blocks.push(quote);
                }
                Item::Tool { summary, result, .. } => {
                    almanac(&mut blocks, &mut answering);
                    let (summary, result) = (one_line(&summary), one_line(&result));
                    blocks.push(if result.is_empty() {
                        format!("> {summary}")
                    } else {
                        format!("> {summary} — {result}")
                    });
                }
                Item::Text { text, .. } => {
                    almanac(&mut blocks, &mut answering);
                    push_text(&mut blocks, &text);
                }
                Item::Condensed { summary } => {
                    blocks.push(format!("*Earlier messages were condensed for the model:* {}", summary.trim()));
                }
            }
        }
        blocks.join("\n\n") + "\n"
    }

    /// A title from the first thing the person said, until a better one is made.
    pub fn provisional_title(&self) -> String {
        let first = self.messages.iter().position(|m| m.role == "user");
        let text = first.map_or("", |i| said(self.messages[i].text()));
        // A message that's only attachments is named for them.
        let named;
        let first = match first.and_then(|i| self.attachments.get(&i)) {
            Some(files) if text.trim().is_empty() => {
                named = files.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
                named.as_str()
            }
            _ => text,
        };
        let words: Vec<&str> = first.split_whitespace().take(8).collect();
        let mut t = words.join(" ");
        if first.split_whitespace().count() > 8 {
            t.push('…');
        }
        t
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub created: String,
    pub workdir: Option<PathBuf>,
}

/// Where chat `id` is saved. An id that would reach outside the chats folder is refused.
fn saved(ws: &Workspace, id: &str) -> Result<PathBuf> {
    if id.contains(['/', '\\']) || id.starts_with('.') {
        anyhow::bail!("no chat {id}");
    }
    Ok(ws.chats_dir().join(format!("{id}.json")))
}

/// Deletes a saved chat.
pub fn delete(ws: &Workspace, id: &str) -> Result<()> {
    std::fs::remove_file(saved(ws, id)?).with_context(|| format!("no chat {id}"))?;
    crate::attachments::remove_chat(ws, id);
    Ok(())
}

/// Renames a saved chat.
pub fn rename(ws: &Workspace, id: &str, title: &str) -> Result<()> {
    let mut chat = Chat::load(ws, id)?;
    chat.title = title.trim().to_owned();
    chat.save(ws)
}

/// Saved chats, newest first.
pub fn list(ws: &Workspace) -> Vec<ChatSummary> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(ws.chats_dir()) {
        for e in entries.flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Ok(chat) = serde_json::from_str::<Chat>(&text) else { continue };
            let title = if chat.title.is_empty() { chat.provisional_title() } else { chat.title.clone() };
            out.push(ChatSummary { id: chat.id, title, created: chat.created, workdir: chat.workdir });
        }
    }
    out.sort_by(|a, b| b.id.cmp(&a.id));
    out
}

/// Saves chat `id` at `path`: as Almanac's own JSON when the name ends in .json, else as
/// Markdown. `open` is the chat as the app holds it, which may not be saved yet.
pub fn export(ws: &Workspace, id: &str, open: Option<&Chat>, path: &Path, now: NaiveDateTime) -> Result<()> {
    let json = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("json"));
    let exported = now.format("%Y-%m-%d %H:%M").to_string();
    let bytes = match (open, json) {
        (Some(chat), true) => serde_json::to_string_pretty(chat)?.into_bytes(),
        (Some(chat), false) => chat.to_markdown(&exported).into_bytes(),
        // The file as it is, with any fields a newer Almanac added.
        (None, true) => std::fs::read(saved(ws, id)?).with_context(|| format!("no chat {id}"))?,
        (None, false) => Chat::load(ws, id)?.to_markdown(&exported).into_bytes(),
    };
    fsutil::write_atomic(path, &bytes)
}

/// Saves every chat in a new folder in `into`, "Almanac chats <date>": a Markdown file for each,
/// named for its date and title, and their own JSON files, unchanged, in `json/`. `open` has the
/// chats the app holds, which may be newer than what's saved. Returns the folder.
pub fn export_all(ws: &Workspace, into: &Path, open: &HashMap<String, Chat>, now: NaiveDateTime) -> Result<PathBuf> {
    let mut files: Vec<PathBuf> = match std::fs::read_dir(ws.chats_dir()) {
        Ok(entries) => {
            entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e).context("reading the chats folder"),
    };
    files.sort();
    let folder = new_folder(into, &format!("Almanac chats {}", now.format("%Y-%m-%d")))?;
    let json = folder.join("json");
    std::fs::create_dir(&json).with_context(|| format!("creating {}", json.display()))?;
    let exported = now.format("%Y-%m-%d %H:%M").to_string();
    // Lowercase, since Macs and Windows don't tell "Water.md" from "water.md".
    let mut taken = HashSet::new();
    for file in files {
        let (Some(name), Some(id)) = (file.file_name(), file.file_stem().and_then(|s| s.to_str())) else { continue };
        std::fs::copy(&file, json.join(name)).with_context(|| format!("copying {}", file.display()))?;
        // A chat this version can't read still has its JSON copied.
        let chat = match open.get(id) {
            Some(chat) => chat.clone(),
            None => match std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str::<Chat>(&t).ok()) {
                Some(chat) => chat,
                None => continue,
            },
        };
        let day = chat.created.split_whitespace().next().unwrap_or_default();
        let stem = format!("{day} {}", safe_file_name(&chat.display_title())).trim().to_owned();
        let mut name = format!("{stem}.md");
        for n in 2.. {
            if taken.insert(name.to_lowercase()) {
                break;
            }
            name = format!("{stem} {n}.md");
        }
        fsutil::write_atomic(&folder.join(&name), chat.to_markdown(&exported).as_bytes())?;
    }
    Ok(folder)
}

/// Makes a folder named `name` in `dir`, or "<name> 2", "<name> 3" and so on if it's taken.
fn new_folder(dir: &Path, name: &str) -> Result<PathBuf> {
    for n in 1.. {
        let path = if n == 1 { dir.join(name) } else { dir.join(format!("{name} {n}")) };
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e).with_context(|| format!("creating {}", path.display())),
        }
    }
    unreachable!()
}

/// Bytes a file name made from a title may take, leaving room for a date and a number.
const FILE_NAME_MAX: usize = 100;

/// A title made into a file name that works on any computer: without the characters Windows or
/// macOS refuse, a leading dot (which hides a file) or a name Windows keeps for itself, and short
/// enough to keep a date and a number beside it.
pub fn safe_file_name(title: &str) -> String {
    let mut name = String::new();
    let mut chars = title.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            // "Water: how much" reads "Water - how much"; "10:30" reads "10-30".
            ':' if chars.peek().is_none_or(|n| n.is_whitespace()) => name.push_str(" -"),
            '/' | '\\' | '|' | ':' => name.push('-'),
            '*' | '?' | '"' | '<' | '>' => {}
            c if c.is_control() => name.push(' '),
            c => name.push(c),
        }
    }
    let mut name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.trim_start_matches(['.', ' ']).to_owned();
    if name.len() > FILE_NAME_MAX {
        let mut end = FILE_NAME_MAX;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        // End at a word if one ends in the second half.
        end = match name[..end].rfind(' ') {
            Some(space) if space > FILE_NAME_MAX / 2 => space,
            _ => end,
        };
        name.truncate(end);
    }
    // Windows drops dots and spaces at the end of a name.
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return UNTITLED.to_owned();
    }
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit()
            && stem.as_bytes()[3] != b'0');
    if reserved { format!("Chat {name}") } else { name.to_owned() }
}

/// Text on one line, for a heading or a step.
fn one_line(text: &str) -> String {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Adds what was written as a block, unless there's nothing.
fn push_text(blocks: &mut Vec<String>, text: &str) {
    let text = text.trim_start_matches(['\n', '\r']).trim_end();
    if !text.is_empty() {
        blocks.push(text.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{FunctionCall, ToolCall};

    #[test]
    fn transcript_shows_what_the_person_saw() {
        let mut chat = Chat::new("m");
        chat.messages.push(Message::user(format!("How much bleach?{EXCERPTS_MARK}[Water]\n8 drops")));
        chat.messages.push(Message {
            role: "assistant".into(),
            reasoning_content: Some("They want doses.".into()),
            tool_calls: vec![ToolCall {
                id: "c1".into(),
                kind: "function".into(),
                function: FunctionCall { name: "search_library".into(), arguments: r#"{"query":"bleach"}"#.into() },
            }],
            ..Default::default()
        });
        chat.messages.push(Message::tool("c1", "results…"));
        chat.tool_results
            .insert("c1".into(), ToolResult { ok: true, summary: "2 results".into(), change: None, file: None });
        chat.messages.push(Message {
            role: "assistant".into(),
            content: Some("8 drops.".into()),
            ..Default::default()
        });
        let items = chat.transcript();
        assert_eq!(items[0], Item::User { text: "How much bleach?".into(), attachments: vec![] });
        assert_eq!(items[1], Item::Reasoning { text: "They want doses.".into() });
        assert!(
            matches!(&items[2], Item::Tool { summary, ok: Some(true), result, .. } if summary == "Searching for \"bleach\"" && result == "2 results")
        );
        assert_eq!(items[3], Item::Text { text: "8 drops.".into(), sources: vec![] });
        assert_eq!(items.len(), 4);
    }

    #[test]
    fn an_answer_keeps_what_was_shown_and_the_sources_it_named() {
        let mut chat = Chat::new("m");
        chat.messages.push(Message::user("How much bleach?"));
        chat.messages.push(Message {
            role: "assistant".into(),
            content: Some("8 drops.\n\nSources: Water (Bleach)\n\nSources: Water".into()),
            ..Default::default()
        });
        let water =
            SourceRef { id: "prep:12".into(), title: "Water".into(), library: "Prep".into(), ..Default::default() };
        chat.shown
            .insert(1, Shown { text: "8 drops.\n\nSources: Water (Bleach)".into(), sources: vec![water.clone()] });
        chat.context_used = 1234;

        let saved: Chat = serde_json::from_str(&serde_json::to_string(&chat).unwrap()).unwrap();
        assert_eq!(saved.context_used, 1234);
        assert_eq!(
            saved.transcript()[1],
            Item::Text { text: "8 drops.\n\nSources: Water (Bleach)".into(), sources: vec![water] }
        );

        // Chats saved before either was kept still open.
        let mut old = serde_json::to_value(&chat).unwrap();
        old.as_object_mut().unwrap().retain(|k, _| k != "shown" && k != "context_used");
        let old: Chat = serde_json::from_value(old).unwrap();
        assert_eq!(old.context_used, 0);
        assert!(matches!(&old.transcript()[1], Item::Text { sources, .. } if sources.is_empty()));
    }

    #[test]
    fn a_message_shows_its_attachments_not_what_the_model_was_told() {
        use crate::attachments::Kind;
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let mut chat = Chat::new("m");
        let photo = Attachment { name: "IMG_2041.jpg".into(), kind: Kind::Image, bytes: 210_000 };
        chat.messages.push(Message::user(format!(
            "What plant is this?{ATTACHMENTS_MARK}The person attached these…\n\nPhoto: IMG_2041.jpg (shown to you)\n"
        )));
        chat.attachments.insert(0, vec![photo.clone()]);
        assert_eq!(
            chat.transcript()[0],
            Item::User { text: "What plant is this?".into(), attachments: vec![photo.clone()] }
        );
        assert_eq!(chat.provisional_title(), "What plant is this?");
        // Excerpts for a model without tools come after the attachments.
        assert_eq!(said(&format!("Hi{ATTACHMENTS_MARK}files{EXCERPTS_MARK}passages")), "Hi");

        // A message that's only a photo is named for it.
        let mut only = Chat::new("m");
        only.messages.push(Message::user(format!("{ATTACHMENTS_MARK}Photo: IMG_2041.jpg (shown to you)\n")));
        only.attachments.insert(0, vec![photo]);
        assert_eq!(only.provisional_title(), "IMG_2041.jpg");

        // Kept with the chat, and deleted with it.
        chat.save(&ws).unwrap();
        assert_eq!(Chat::load(&ws, &chat.id).unwrap().attachments, chat.attachments);
        let dir = crate::attachments::dir(&ws, &chat.id).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("IMG_2041.jpg"), b"jpeg").unwrap();
        delete(&ws, &chat.id).unwrap();
        assert!(!dir.exists());
    }

    fn call(id: &str, name: &str, arguments: &str) -> ToolCall {
        ToolCall {
            id: id.into(),
            kind: "function".into(),
            function: FunctionCall { name: name.into(), arguments: arguments.into() },
        }
    }

    fn answer(text: &str) -> Message {
        Message { role: "assistant".into(), content: Some(text.into()), ..Default::default() }
    }

    #[test]
    fn markdown_shows_the_chat_as_the_person_saw_it() {
        use crate::attachments::Kind;
        let mut chat = Chat::new("Qwen4-35B-A3B-Q4_K_M");
        chat.title = "Disinfecting water with bleach".into();
        chat.created = "2026-12-12 09:15".into();
        chat.messages.push(Message::user("Our power may be out for a week. What about water?"));
        chat.messages.push(answer("Store a gallon per person per day."));
        chat.condensed = Some(Condensed { upto: 2, summary: "Planning water for a week without power.\n".into() });
        chat.messages.push(Message::user(format!(
            "How much bleach for this jug?{ATTACHMENTS_MARK}Photo: jug.jpg (shown to you)\n"
        )));
        chat.attachments.insert(
            2,
            vec![
                Attachment { name: "jug.jpg".into(), kind: Kind::Image, bytes: 210_000 },
                Attachment { name: "Water test.pdf".into(), kind: Kind::Document, bytes: 88_000 },
            ],
        );
        chat.messages.push(Message {
            role: "assistant".into(),
            reasoning_content: Some("They want a dose.\n\nThe prep docs have a table.  \n".into()),
            tool_calls: vec![
                call("c1", "search_library", r#"{"query":"bleach drops per gallon"}"#),
                call("c2", "read_passage", r#"{"id":"prep-docs:12"}"#),
            ],
            ..Default::default()
        });
        chat.messages.push(Message::tool("c1", "results…"));
        chat.messages.push(Message::tool("c2", "passage…"));
        chat.tool_results.insert(
            "c1".into(),
            ToolResult {
                ok: true,
                summary: "2 results: Making water safe to drink; family-plan".into(),
                change: None,
                file: None,
            },
        );
        // c2 was stopped before it had a result.
        chat.messages.push(answer("8 drops per gallon.\n\nSources: Prep docs (Bleach)\n\nSources: Prep docs"));
        chat.shown.insert(
            6,
            Shown {
                text: "8 drops per gallon.\n\nSources: Prep docs (Disinfecting with bleach)\n".into(),
                sources: vec![],
            },
        );

        assert_eq!(
            chat.to_markdown("2026-12-18 14:05"),
            "# Disinfecting water with bleach

Started 2026-12-12 09:15 · Model: Qwen4-35B-A3B-Q4_K_M · Exported from Almanac 2026-12-18 14:05

## You

Our power may be out for a week. What about water?

## Almanac

Store a gallon per person per day.

*Earlier messages were condensed for the model:* Planning water for a week without power.

## You

How much bleach for this jug?

Attached: jug.jpg, Water test.pdf

## Almanac

> Thinking: They want a dose.
>
> The prep docs have a table.

> Searching for \"bleach drops per gallon\" — 2 results: Making water safe to drink; family-plan

> Reading prep-docs:12

8 drops per gallon.

Sources: Prep docs (Disinfecting with bleach)
"
        );
    }

    #[test]
    fn markdown_of_an_untitled_chat() {
        let mut chat = Chat::new("");
        chat.created = "2026-12-12 09:15".into();
        assert_eq!(
            chat.to_markdown("2026-12-18 14:05"),
            "# Untitled chat\n\nStarted 2026-12-12 09:15 · Exported from Almanac 2026-12-18 14:05\n"
        );

        // Named for what was said until it has a title, and a photo alone gets no empty block.
        chat.messages.push(Message::user(format!("{ATTACHMENTS_MARK}Photo: fern.jpg (shown to you)\n")));
        let fern = Attachment { name: "fern.jpg".into(), kind: crate::attachments::Kind::Image, bytes: 1 };
        chat.attachments.insert(0, vec![fern]);
        chat.messages.push(answer("A fern."));
        assert!(chat.to_markdown("2026-12-18 14:05").starts_with("# fern.jpg\n\n"));
        assert!(
            chat.to_markdown("2026-12-18 14:05").ends_with("## You\n\nAttached: fern.jpg\n\n## Almanac\n\nA fern.\n")
        );
    }

    #[test]
    fn file_names_work_on_any_computer() {
        assert_eq!(safe_file_name("Bleach: how much?"), "Bleach - how much");
        assert_eq!(safe_file_name("Meet at 10:30"), "Meet at 10-30");
        assert_eq!(safe_file_name("1/2 cup\\water|ice"), "1-2 cup-water-ice");
        assert_eq!(safe_file_name(r#"The "best" <knot>*"#), "The best knot");
        assert_eq!(safe_file_name("Line one\nline two\ttab"), "Line one line two tab");
        // A leading dot would hide the file; Windows drops trailing dots.
        assert_eq!(safe_file_name("  .hidden  notes "), "hidden notes");
        assert_eq!(safe_file_name("Wait for it..."), "Wait for it");
        for empty in ["", "   ", "...", "???", " \n "] {
            assert_eq!(safe_file_name(empty), UNTITLED, "{empty:?}");
        }
        // Names Windows keeps for devices.
        assert_eq!(safe_file_name("con"), "Chat con");
        assert_eq!(safe_file_name("LPT1.notes"), "Chat LPT1.notes");
        assert_eq!(safe_file_name("COM0"), "COM0");
        assert_eq!(safe_file_name("Console"), "Console");

        let long = safe_file_name(&"word ".repeat(60));
        assert!(long.len() <= FILE_NAME_MAX && long.len() > FILE_NAME_MAX / 2, "{long:?}");
        assert!(long.split(' ').all(|w| w == "word"), "{long:?}");
        // Cut between characters, not inside one.
        let water = safe_file_name(&"水".repeat(80));
        assert_eq!(water, "水".repeat(FILE_NAME_MAX / 3));
    }

    #[test]
    fn exporting_chats() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let out = home.path().join("Documents");
        std::fs::create_dir_all(out.join("Almanac chats 2026-12-18")).unwrap();
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 18).unwrap().and_hms_opt(14, 5, 0).unwrap();

        let mut chats = Vec::new();
        for (id, said) in [("2026-12-12-091500-aaaa", "First"), ("2026-12-12-101500-bbbb", "Second")] {
            let mut chat = Chat::new("m");
            chat.id = id.into();
            chat.title = "Water: how much?".into();
            chat.created = "2026-12-12 09:15".into();
            chat.messages.push(Message::user(said));
            chat.save(&ws).unwrap();
            chats.push(chat);
        }
        // A newer Almanac's chat, which this one can't read, is still kept.
        std::fs::write(ws.chats_dir().join("2026-12-13-080000-cccc.json"), b"{\"future\": true}").unwrap();
        // The open copy of a chat is newer than the saved one.
        let mut newer = chats[1].clone();
        newer.messages.push(answer("Eight drops."));
        let open = HashMap::from([(newer.id.clone(), newer)]);

        let folder = export_all(&ws, &out, &open, now).unwrap();
        assert_eq!(folder, out.join("Almanac chats 2026-12-18 2"));
        let first = std::fs::read_to_string(folder.join("2026-12-12 Water - how much.md")).unwrap();
        assert!(first.starts_with(
            "# Water: how much?\n\nStarted 2026-12-12 09:15 · Model: m · Exported from Almanac 2026-12-18 14:05\n"
        ));
        assert!(first.ends_with("## You\n\nFirst\n"));
        let second = std::fs::read_to_string(folder.join("2026-12-12 Water - how much 2.md")).unwrap();
        assert!(second.ends_with("## You\n\nSecond\n\n## Almanac\n\nEight drops.\n"));
        for id in ["2026-12-12-091500-aaaa", "2026-12-12-101500-bbbb", "2026-12-13-080000-cccc"] {
            let name = format!("{id}.json");
            let saved = std::fs::read(ws.chats_dir().join(&name)).unwrap();
            assert_eq!(std::fs::read(folder.join("json").join(&name)).unwrap(), saved);
        }
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 3);

        // One chat: Markdown, or its JSON when the name says so.
        let md = out.join("water.md");
        export(&ws, &chats[0].id, None, &md, now).unwrap();
        assert_eq!(std::fs::read_to_string(&md).unwrap(), first);
        let json = out.join("water.JSON");
        export(&ws, &chats[0].id, None, &json, now).unwrap();
        assert_eq!(std::fs::read(&json).unwrap(), std::fs::read(chats[0].path(&ws)).unwrap());
        // A chat open in the app but not saved yet.
        let mut draft = Chat::new("m");
        draft.messages.push(Message::user("Not saved yet"));
        export(&ws, &draft.id, Some(&draft), &md, now).unwrap();
        assert!(std::fs::read_to_string(&md).unwrap().ends_with("## You\n\nNot saved yet\n"));
        assert!(export(&ws, "../settings", None, &md, now).is_err());
    }
}
