//! Saved conversations: `chats/<id>.json`, one file per chat.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use anyhow::{Context, Result};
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
        if id.contains(['/', '\\']) || id.starts_with('.') {
            anyhow::bail!("no chat {id}");
        }
        let path = ws.chats_dir().join(format!("{id}.json"));
        let text = std::fs::read_to_string(&path).with_context(|| format!("no chat {id}"))?;
        Ok(serde_json::from_str(&text)?)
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

/// Deletes a saved chat.
pub fn delete(ws: &Workspace, id: &str) -> Result<()> {
    if id.contains(['/', '\\']) || id.starts_with('.') {
        anyhow::bail!("no chat {id}");
    }
    let path = ws.chats_dir().join(format!("{id}.json"));
    std::fs::remove_file(&path).with_context(|| format!("no chat {id}"))?;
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
}
