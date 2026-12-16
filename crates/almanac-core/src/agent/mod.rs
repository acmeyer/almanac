//! The agent: answers a message by streaming the model's reply and running the tools it asks
//! for, round after round, until it answers without a tool call.
//!
//! Front ends receive [`Event`]s as it works, and answer approval requests.

pub mod condense;
pub mod prompt;
pub mod sources;
pub mod tools;

use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use serde::Serialize;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::access::Access;
use crate::attachments::{self, Attachment};
use crate::chats::{ATTACHMENTS_MARK, Chat, Condensed, EXCERPTS_MARK};
use crate::engine::TemplateCaps;
use crate::library::Libraries;
use crate::llm::{Delta, Llm, Message, Request};
use crate::sandbox;
use crate::settings::{AgentSettings, Mode};
use crate::undo::Undo;
use crate::workspace::Workspace;
pub use tools::{Action, Allowances, SourceRef};

#[derive(Debug)]
pub enum Event {
    Reasoning(String),
    Text(String),
    /// The text streamed so far this round isn't the answer: the model is asked again.
    Retry(String),
    ToolStart {
        id: String,
        name: String,
        summary: String,
    },
    /// `change`: the file change it made, which can be undone.
    ToolEnd {
        id: String,
        name: String,
        ok: bool,
        summary: String,
        change: Option<u64>,
        /// The file it wrote.
        file: Option<PathBuf>,
    },
    Approval(ApprovalRequest),
    Notice(String),
    /// The chat is nearly full: its earlier part is being condensed before the answer.
    Condensing,
    /// Condensing is over: what it did, or `None` if it didn't (a notice says why).
    Condensed(Option<Condensation>),
}

/// What condensing a chat did (see [`Agent::condense`]).
#[derive(Debug, Clone, Serialize)]
pub struct Condensation {
    pub summary: String,
    /// The person's messages after the condensed part, kept as they are.
    pub kept: usize,
    /// Tokens the chat fills now, roughly.
    pub context_used: u32,
}

/// What fills a chat's context (see [`Agent::context_report`]).
#[derive(Debug, Clone, Serialize)]
pub struct ContextReport {
    /// Tokens of context the model has.
    pub context: u32,
    /// Tokens the chat fills.
    pub used: u32,
    /// `used` is the engine's count after the last answer, not an estimate.
    pub measured: bool,
    /// What fills it, in the order it's sent.
    pub parts: Vec<ContextPart>,
    /// The summary the model sees of the condensed part, if any.
    pub summary: Option<String>,
    /// Whether chats are condensed when they reach `condense_at` tokens.
    pub condense: bool,
    pub condense_at: u32,
    /// There's an earlier part that could be condensed now.
    pub can_condense: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContextPart {
    /// instructions (the system prompt and tool descriptions), summary (of the condensed
    /// part), you (the person's messages), answers, or results (tool results and passages).
    pub part: &'static str,
    pub tokens: u32,
}

#[derive(Debug)]
pub struct ApprovalRequest {
    pub action: Action,
    pub reply: oneshot::Sender<Decision>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    Once,
    /// Allow this kind of action (file changes, or commands) for the rest of the chat.
    Always,
    /// No, optionally saying why or what to do instead.
    Deny(Option<String>),
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TurnStats {
    pub rounds: u32,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub tokens_per_second: f64,
    pub cancelled: bool,
    /// The answer hit the length limit.
    pub cut_off: bool,
    pub sources: Vec<SourceRef>,
    /// The documents the answer's Sources line names, to open from it.
    pub cited: Vec<SourceRef>,
    /// Tokens of the model's context the chat fills now: the last prompt and its answer, not
    /// counting the answer's thinking (which isn't sent again).
    pub context_used: u32,
}

/// Said to the model (not shown to the person) when it has used all its tool rounds.
const FINAL_NUDGE: &str = "(Note from Almanac, not the person: you've used all your tool calls for this message. \
    Answer now from what you have. Do not call any more tools.)";
/// Said when the person asked it to look something up and it answered from memory.
const SEARCH_NUDGE: &str = "(Note from Almanac, not the person: they asked you to look this up. Search the \
    libraries with search_library before you answer.)";

fn asked_to_search(text: &str) -> bool {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(
            r"(?i)\b(look (it|that|this|them|those) up|look up|search (the )?(library|libraries|for|it|that|this)|check (the library|your sources|a source|the libraries)|look (in|through) the library|find (a|the|me a|some) sources?|what does the library say|in the library)\b",
        )
        .unwrap()
    })
    .is_match(text)
}

pub struct Agent {
    pub ws: Workspace,
    pub llm: Llm,
    pub caps: TemplateCaps,
    /// Tokens of context the engine was started with.
    pub context: u32,
    pub libs: Libraries,
    pub undo: Undo,
    pub mode: Mode,
    pub settings: AgentSettings,
    pub allow: Allowances,
    /// The model can see photos (the engine has its vision projector loaded).
    pub vision: bool,
}

impl Agent {
    pub fn new(ws: Workspace, llm: Llm, caps: TemplateCaps, context: u32, libs: Libraries, mode: Mode) -> Agent {
        let undo = Undo::new(&ws.state_dir());
        let settings = ws.settings.agent.clone();
        Agent { ws, llm, caps, context, libs, undo, mode, settings, allow: Allowances::default(), vision: false }
    }

    fn tools_supported(&self) -> bool {
        self.caps.supports_tools || self.caps.supports_tool_calls
    }

    pub fn workdir(&self, chat: &Chat) -> PathBuf {
        chat.workdir.clone().unwrap_or_else(|| self.ws.root.clone())
    }

    /// The system prompt for a chat as things stand now.
    pub fn system_prompt(&self, chat: &Chat) -> Result<String> {
        let access = Access::new(&self.ws, &chat.grants, self.mode)?;
        let memory = crate::memory::notes(&self.ws.memory_path());
        let summaries = self.libs.summaries();
        Ok(prompt::system_prompt(&prompt::PromptInfo {
            access: &access,
            workdir: &self.workdir(chat),
            libraries: &summaries,
            memory: &memory,
            tools: self.tools_supported(),
            sandbox: sandbox::kind(),
        }))
    }

    /// Points each document an answer cites at the passages it drew on (see
    /// [`sources::used_passages`]), out of all it saw of the document. Failing that, at what was
    /// read of it.
    fn mark_used(&self, cited: &mut [SourceRef], read: &[SourceRef], seen: &[SourceRef], answer: &str, question: &str) {
        let span = |r: &SourceRef| if r.span.is_empty() { vec![r.id.clone()] } else { r.span.clone() };
        for c in cited.iter_mut().filter(|c| !c.id.is_empty()) {
            let mut ids: Vec<String> = Vec::new();
            for r in read.iter().chain(seen).filter(|r| r.title == c.title && !r.id.is_empty()) {
                for id in span(r) {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
            let passages: Vec<(String, String)> =
                ids.into_iter().filter_map(|id| Some((id.clone(), self.libs.passage_text(&id).ok()??))).collect();
            let used = sources::used_passages(answer, question, &passages);
            if let Some(best) = used.first() {
                c.id = best.clone();
                c.marks = used;
                c.matched = true;
            } else {
                c.marks = span(c);
            }
        }
    }

    /// Characters of the system prompt and tool descriptions a turn sends.
    fn instruction_chars(&self, chat: &Chat) -> Result<usize> {
        let tools = if self.tools_supported() {
            serde_json::to_string(&tools::definitions(!self.libs.is_empty(), self.mode))?.len()
        } else {
            0
        };
        Ok(self.system_prompt(chat)?.len() + tools)
    }

    /// Characters the next turn would send before the new message, roughly.
    fn request_chars(&self, chat: &Chat) -> Result<usize> {
        let summary = chat.condensed.as_ref().map_or(0, |c| condense::note(&c.summary).len());
        let messages: usize = chat.messages[chat.condensed_upto()..].iter().map(condense::sent_chars).sum();
        Ok(self.instruction_chars(chat)? + summary + messages + self.photo_chars(chat))
    }

    /// Characters the photos attached to the chat's messages count as, when the model sees them
    /// (messages kept with a chat don't hold them).
    fn photo_chars(&self, chat: &Chat) -> usize {
        if !self.vision {
            return 0;
        }
        let photos = chat.attachments.range(chat.condensed_upto()..).flat_map(|(_, l)| l);
        photos.filter(|a| a.kind == attachments::Kind::Image).count() * condense::IMAGE_CHARS
    }

    /// The photos attached to the chat's messages (after any condensed part), for the engine, by
    /// message index: none if the model can't see them.
    fn photos(&self, chat: &Chat) -> BTreeMap<usize, Vec<String>> {
        let mut out = BTreeMap::new();
        if !self.vision {
            return out;
        }
        for (&i, list) in chat.attachments.range(chat.condensed_upto()..) {
            let urls: Vec<String> = list
                .iter()
                .filter(|a| a.kind == attachments::Kind::Image)
                .filter_map(|a| attachments::data_url(&attachments::path(&self.ws, &chat.id, &a.name).ok()?).ok())
                .collect();
            if !urls.is_empty() {
                out.insert(i, urls);
            }
        }
        out
    }

    /// The person's message with what's said about its attachments (see
    /// [`attachments::describe`]): documents' text gets up to a quarter of the context.
    fn with_attachments(&self, chat: &Chat, input: &str, attached: &[Attachment]) -> String {
        if attached.is_empty() {
            return input.to_owned();
        }
        let room = ((self.context as f64 * 0.25 * condense::CHARS_PER_TOKEN) as usize).max(4000);
        let about = attachments::describe(&self.ws, &chat.id, attached, room, self.vision, self.tools_supported());
        format!("{input}{ATTACHMENTS_MARK}{about}")
    }

    /// Characters the latest exchanges kept as they are may fill when condensing.
    fn keep_chars(&self) -> usize {
        (self.context as f64 * condense::KEEP * condense::CHARS_PER_TOKEN) as usize
    }

    /// Whether to condense the chat before a message of `adding` characters: condensing is on,
    /// the chat is nearly full, and there's an earlier part to condense.
    fn should_condense(&self, chat: &Chat, adding: usize) -> Result<bool> {
        if !self.settings.condense || self.context == 0 {
            return Ok(false);
        }
        let used = if chat.context_used > 0 { chat.context_used } else { condense::tokens(self.request_chars(chat)?) };
        let at = (self.context as f64 * condense::AT) as u32;
        Ok(used + condense::tokens(adding) >= at
            && condense::cut(&chat.messages, chat.condensed_upto(), self.keep_chars()).is_some())
    }

    /// Condenses the earlier part of the chat: the model sums it up (with the summary of any
    /// part condensed before), and sees the summary in its place from then on. The latest
    /// exchanges stay as they are. `None` if there was nothing to condense, or it was cancelled.
    pub async fn condense(&self, chat: &mut Chat, cancel: &CancellationToken) -> Result<Option<Condensation>> {
        let from = chat.condensed_upto();
        let Some(upto) = condense::cut(&chat.messages, from, self.keep_chars()) else { return Ok(None) };
        let before = self.request_chars(chat)?;
        // Room for the summary, and for thinking when the model can't be told not to (up to a
        // quarter of the context: a longer think runs out of room and condensing gives way).
        let quiet = self.caps.supports_reasoning_effort;
        let thinking = match (quiet, self.settings.reasoning_budget()) {
            (true, _) => 0,
            (false, -1) => 8192,
            (false, n) => n.max(0) as u32,
        }
        .min(self.context / 4);
        let max_tokens = 1200 + thinking;
        let room = self.context.saturating_sub(max_tokens + 1000) as f64 * 3.0;
        let max_chars = room.min(self.context as f64 * 0.6 * condense::CHARS_PER_TOKEN).max(2000.0) as usize;
        let transcript = condense::transcript(&chat.messages[from..upto], max_chars);
        let messages = condense::request(&transcript, chat.condensed.as_ref().map(|c| c.summary.as_str()));
        let req = Request {
            messages: &messages,
            max_tokens: Some(max_tokens),
            reasoning_effort: quiet.then_some("none"),
            temperature: Some(0.3),
            ..Default::default()
        };
        let done = self.llm.stream(&req, cancel, |_| {}).await?;
        if done.cancelled {
            return Ok(None);
        }
        let summary = done.content.trim().to_owned();
        if summary.is_empty() {
            anyhow::bail!("the model wrote no summary");
        }
        chat.condensed = Some(Condensed { upto, summary: summary.clone() });
        // The engine counted the chat after its last answer: scale that by how much smaller it is.
        let after = self.request_chars(chat)?;
        chat.context_used = if chat.context_used > 0 && before > 0 {
            (chat.context_used as f64 * after as f64 / before as f64).round() as u32
        } else {
            condense::tokens(after)
        };
        let kept = chat.messages[upto..].iter().filter(|m| m.role == "user").count();
        Ok(Some(Condensation { summary, kept, context_used: chat.context_used }))
    }

    /// What fills the chat's context: its size, scaled to the engine's count after the last
    /// answer when there is one.
    pub fn context_report(&self, chat: &Chat) -> Result<ContextReport> {
        let from = chat.condensed_upto();
        let (mut you, mut answers, mut results) = (0, 0, 0);
        for m in &chat.messages[from..] {
            match m.role.as_str() {
                "user" => {
                    // Library excerpts added for a model without tools are results.
                    let text = m.text();
                    let passages = text.find(EXCERPTS_MARK).map_or(0, |at| text.len() - at);
                    you += condense::sent_chars(m) - passages;
                    results += passages;
                }
                "assistant" => answers += condense::sent_chars(m),
                _ => results += condense::sent_chars(m),
            }
        }
        you += self.photo_chars(chat);
        let summary = chat.condensed.as_ref().map_or(0, |c| condense::note(&c.summary).len());
        let chars = [
            ("instructions", self.instruction_chars(chat)?),
            ("summary", summary),
            ("you", you),
            ("answers", answers),
            ("results", results),
        ];
        let estimate: usize = chars.iter().map(|c| c.1).sum();
        let measured = chat.context_used > 0;
        let used = if measured { chat.context_used } else { condense::tokens(estimate) };
        let scale = used as f64 / estimate.max(1) as f64;
        let parts = chars
            .iter()
            .filter(|c| c.1 > 0)
            .map(|&(part, n)| ContextPart { part, tokens: (n as f64 * scale).round() as u32 })
            .collect();
        Ok(ContextReport {
            context: self.context,
            used,
            measured,
            parts,
            summary: chat.condensed.as_ref().map(|c| c.summary.clone()),
            condense: self.settings.condense,
            condense_at: (self.context as f64 * condense::AT) as u32,
            can_condense: condense::cut(&chat.messages, from, self.keep_chars()).is_some(),
        })
    }

    /// Answers `input` in `chat`, sending events as it goes. The chat is saved when done.
    pub async fn turn(
        &mut self,
        chat: &mut Chat,
        input: &str,
        events: &mpsc::UnboundedSender<Event>,
        cancel: &CancellationToken,
    ) -> Result<TurnStats> {
        self.turn_with(chat, input, Vec::new(), events, cancel).await
    }

    /// A turn on a message with files or photos attached, already kept with the chat (see
    /// [`attachments::take`]).
    pub async fn turn_with(
        &mut self,
        chat: &mut Chat,
        input: &str,
        attached: Vec<Attachment>,
        events: &mpsc::UnboundedSender<Event>,
        cancel: &CancellationToken,
    ) -> Result<TurnStats> {
        let mut stats = TurnStats::default();
        let content = self.with_attachments(chat, input, &attached);
        let photos =
            if self.vision { attached.iter().filter(|a| a.kind == attachments::Kind::Image).count() } else { 0 };
        // A chat nearly full is condensed first, so the answer has room.
        if self.should_condense(chat, content.len() + photos * condense::IMAGE_CHARS)? {
            let _ = events.send(Event::Condensing);
            match self.condense(chat, cancel).await {
                Ok(done) => {
                    let _ = events.send(Event::Condensed(done));
                }
                Err(e) => {
                    let _ = events.send(Event::Condensed(None));
                    let _ = events.send(Event::Notice(format!(
                        "Couldn't condense the earlier part of this chat ({e}). Its oldest parts are left out \
                         instead to make room."
                    )));
                }
            }
            if cancel.is_cancelled() {
                chat.messages.push(Message::user(&content));
                if !attached.is_empty() {
                    chat.attachments.insert(chat.messages.len() - 1, attached);
                }
                if chat.title.is_empty() {
                    chat.title = chat.provisional_title();
                }
                chat.save(&self.ws)?;
                stats.cancelled = true;
                return Ok(stats);
            }
        }
        let access = Access::new(&self.ws, &chat.grants, self.mode)?;
        let workdir = self.workdir(chat);
        let mut prompt = self.system_prompt(chat)?;
        if let Some(c) = &chat.condensed {
            prompt.push_str(&condense::note(&c.summary));
        }
        let system = Message::system(prompt);
        let has_libraries = !self.libs.is_empty();
        let use_tools = self.tools_supported();
        let tool_defs = tools::definitions(has_libraries, self.mode);
        let mut read: Vec<SourceRef> = Vec::new();
        let mut seen: Vec<SourceRef> = Vec::new();
        let mut library_used = false;

        let mut user = Message::user(&content);
        if has_libraries && !use_tools {
            // A model without tool calls gets the best library passages with the question.
            let hits = self.libs.search(input, None, 3)?;
            let mut blocks = Vec::new();
            for h in hits {
                if let Some(p) = self.libs.read(&h.id, 2500)? {
                    blocks.push(format!("[{} ({})]\n{}", p.title, p.library, p.text));
                    read.push(SourceRef {
                        id: p.id,
                        title: p.title,
                        library: p.library,
                        location: p.location,
                        excerpt: p.text,
                        span: p.ids,
                        ..Default::default()
                    });
                }
            }
            if !blocks.is_empty() {
                library_used = true;
                user.content = Some(format!("{content}{EXCERPTS_MARK}{}", blocks.join("\n\n")));
                let names: Vec<&str> = read.iter().map(|r| r.title.as_str()).collect();
                let _ = events.send(Event::Notice(format!("Attached from the library: {}", names.join("; "))));
            }
        }
        chat.messages.push(user);
        if !attached.is_empty() {
            chat.attachments.insert(chat.messages.len() - 1, attached);
        }
        let turn_start = chat.messages.len();
        let photos = self.photos(chat);

        let mut must_search = has_libraries && use_tools && asked_to_search(input);
        let mut searched = false;
        let mut nudge: Option<&str> = None;
        let mut filter = sources::Filter::new(input);
        let max_rounds = self.settings.max_rounds.max(1);

        loop {
            let last_round = stats.rounds + 1 >= max_rounds;
            let offer_tools = use_tools && !last_round;
            if use_tools && last_round && nudge.is_none() {
                nudge = Some(FINAL_NUDGE);
            }
            // A condensed chat's earlier part is in the system prompt, summed up.
            let from = chat.condensed_upto();
            let mut window = chat.messages[from..].to_vec();
            for (&i, urls) in photos.range(from..) {
                if let Some(m) = window.get_mut(i - from) {
                    m.images = urls.clone();
                }
            }
            let mut messages = Vec::with_capacity(window.len() + 2);
            messages.push(system.clone());
            messages.extend(fit_context(&window, turn_start - from, self.context));
            if let Some(n) = nudge {
                messages.push(Message::user(n));
            }
            let reasoning_off = self.settings.reasoning == "off" && self.caps.supports_reasoning_effort;
            let req = Request {
                messages: &messages,
                tools: offer_tools.then_some(tool_defs.as_slice()),
                reasoning_effort: reasoning_off.then_some("none"),
                ..Default::default()
            };

            let mut streamed = String::new();
            // This round's text as the person sees it, Sources line checked.
            let mut shown_text = String::new();
            let completion = self
                .llm
                .stream(&req, cancel, |d| match d {
                    Delta::Text(t) => {
                        streamed.push_str(&t);
                        let shown = filter.push(&t);
                        if !shown.is_empty() {
                            shown_text.push_str(&shown);
                            let _ = events.send(Event::Text(shown));
                        }
                    }
                    Delta::Reasoning(t) => {
                        let _ = events.send(Event::Reasoning(t));
                    }
                    Delta::ToolCall(_) => {}
                })
                .await?;
            stats.rounds += 1;
            stats.prompt_tokens = completion.prompt_tokens;
            stats.completion_tokens += completion.completion_tokens;
            // The answer's thinking isn't sent again with the next message.
            if completion.prompt_tokens > 0 {
                stats.context_used = completion.prompt_tokens
                    + completion.completion_tokens.saturating_sub(condense::tokens(completion.reasoning.len()));
            }
            if completion.tokens_per_second > 0.0 {
                stats.tokens_per_second = completion.tokens_per_second;
            }
            stats.cut_off |= completion.finish_reason == "length";
            nudge = None;

            if completion.cancelled {
                stats.cancelled = true;
                let tail = filter.finish_before_tools(&read, &seen);
                if !tail.is_empty() {
                    let _ = events.send(Event::Text(tail));
                }
                if !completion.content.is_empty() {
                    chat.messages.push(Message {
                        role: "assistant".into(),
                        content: Some(completion.content + crate::chats::STOPPED_MARK),
                        ..Default::default()
                    });
                }
                break;
            }

            let mut calls = completion.tool_calls.clone();
            if !offer_tools {
                calls.clear(); // a last-round tool call can't be run
            }
            if must_search && !searched && calls.is_empty() {
                // Asked to look it up, it answered from memory: ask again, once.
                must_search = false;
                filter = sources::Filter::new(input);
                let _ = events.send(Event::Retry("searching the libraries first".into()));
                nudge = Some(SEARCH_NUDGE);
                continue;
            }

            chat.messages.push(Message {
                role: "assistant".into(),
                content: Some(completion.content.clone()).filter(|c| !c.is_empty()),
                reasoning_content: Some(completion.reasoning.clone()).filter(|r| !r.is_empty()),
                tool_calls: calls.clone(),
                ..Default::default()
            });

            if calls.is_empty() {
                let tail = filter.finish(&read, &seen, library_used);
                if !tail.is_empty() {
                    shown_text.push_str(&tail);
                    let _ = events.send(Event::Text(tail));
                }
                // Kept as shown, with what its Sources line names, for showing the chat again.
                stats.cited = sources::cited(&shown_text, &read, &seen);
                self.mark_used(&mut stats.cited, &read, &seen, &shown_text, input);
                if !shown_text.trim().is_empty() {
                    let shown = crate::chats::Shown { text: shown_text, sources: stats.cited.clone() };
                    chat.shown.insert(chat.messages.len() - 1, shown);
                }
                break;
            }
            // Text written before tool calls is shown as it came, its Sources line (if any) checked
            // against what was read so far; start the answer's check afresh.
            let tail = filter.finish_before_tools(&read, &seen);
            if !tail.is_empty() {
                let _ = events.send(Event::Text(tail));
            }
            filter = sources::Filter::new(input);

            for call in &calls {
                let name = call.function.name.as_str();
                let args = call.args();
                let summary = tools::describe(name, &args);
                let _ = events.send(Event::ToolStart { id: call.id.clone(), name: name.into(), summary });
                let mut ctx = tools::Ctx {
                    ws: &self.ws,
                    access: &access,
                    libs: &self.libs,
                    undo: &self.undo,
                    chat_id: &chat.id,
                    workdir: &workdir,
                    known: &mut chat.known_passages,
                    command_timeout: self.settings.command_timeout,
                    cancel,
                };
                let outcome = match tools::check(&ctx, name, &args, &self.allow) {
                    tools::Check::Refuse(why) => {
                        tools::Outcome { text: format!("Error: {why}"), summary: why, ..Default::default() }
                    }
                    tools::Check::Ready => tools::run(&mut ctx, name, &args).await,
                    tools::Check::Ask(action) => {
                        let is_command = action.is_command();
                        let (tx, rx) = oneshot::channel();
                        let _ = events.send(Event::Approval(ApprovalRequest { action, reply: tx }));
                        let decision = tokio::select! {
                            d = rx => d.unwrap_or(Decision::Deny(None)),
                            _ = cancel.cancelled() => Decision::Deny(Some("stopped".into())),
                        };
                        match decision {
                            Decision::Once => tools::run(&mut ctx, name, &args).await,
                            Decision::Always => {
                                if is_command {
                                    self.allow.commands = true
                                } else {
                                    self.allow.writes = true
                                }
                                tools::run(&mut ctx, name, &args).await
                            }
                            Decision::Deny(why) => {
                                let why = why.filter(|w| !w.trim().is_empty());
                                tools::Outcome {
                                    text: match &why {
                                        Some(w) => format!("The person declined this. They said: {w}"),
                                        None => "The person declined this. Don't try it again; ask what they'd like instead.".into(),
                                    },
                                    summary: "Declined".into(),
                                    ..Default::default()
                                }
                            }
                        }
                    }
                };
                if name == "search_library" {
                    searched = true;
                }
                for s in &outcome.seen {
                    if !seen.contains(s) {
                        seen.push(s.clone());
                    }
                }
                if let Some(src) = &outcome.source {
                    if name == "read_passage" {
                        library_used = true;
                    }
                    if !read.contains(src) {
                        read.push(src.clone());
                    }
                }
                chat.tool_results.insert(
                    call.id.clone(),
                    crate::chats::ToolResult {
                        ok: outcome.ok,
                        summary: outcome.summary.clone(),
                        change: outcome.change,
                        file: outcome.file.clone(),
                    },
                );
                let _ = events.send(Event::ToolEnd {
                    id: call.id.clone(),
                    name: name.into(),
                    ok: outcome.ok,
                    summary: outcome.summary,
                    change: outcome.change,
                    file: outcome.file,
                });
                chat.messages.push(Message::tool(&call.id, outcome.text));
                if cancel.is_cancelled() {
                    break;
                }
            }
            if cancel.is_cancelled() {
                stats.cancelled = true;
                break;
            }
        }
        stats.sources = read.into_iter().filter(|s| !s.library.is_empty()).collect();
        if stats.context_used > 0 {
            chat.context_used = stats.context_used;
        }
        if chat.title.is_empty() {
            chat.title = chat.provisional_title();
        }
        chat.save(&self.ws)?;
        Ok(stats)
    }

    /// A short title for a chat, written by the model.
    pub async fn make_title(&self, chat: &Chat) -> Option<String> {
        let first = chat.messages.iter().find(|m| m.role == "user")?.text().chars().take(600).collect::<String>();
        let messages = [
            Message::system("You write short titles for conversations."),
            Message::user(format!(
                "Write a title of 2 to 6 words for a conversation that starts with this message. Reply with the title only.\n\n{first}"
            )),
        ];
        let req = Request {
            messages: &messages,
            max_tokens: Some(30),
            reasoning_effort: self.caps.supports_reasoning_effort.then_some("none"),
            temperature: Some(0.3),
            ..Default::default()
        };
        let title = self.llm.complete(&req).await.ok()?;
        let title =
            title.lines().find(|l| !l.trim().is_empty())?.trim().trim_matches(['"', '*', '#', ' ', '.']).to_owned();
        (!title.is_empty() && title.chars().count() <= 80).then_some(title)
    }
}

/// The chat's messages, shortened to fit the context: old tool results are cut down first,
/// then the oldest exchanges are dropped. Messages from this turn (`turn_start` on) are kept.
fn fit_context(messages: &[Message], turn_start: usize, context: u32) -> Vec<Message> {
    // About 3.5 characters per token, leaving a quarter of the context for the answer.
    let budget = (context as f64 * 0.75 * condense::CHARS_PER_TOKEN) as usize;
    let size = |ms: &[Message]| -> usize { ms.iter().map(condense::chars).sum() };
    let mut out: Vec<Message> = messages.to_vec();
    if size(&out) <= budget {
        return out;
    }
    // This turn's own user message and everything after it are kept as they are.
    let mut protect = turn_start.saturating_sub(1).min(out.len());
    for m in out[..protect].iter_mut() {
        m.reasoning_content = None;
    }
    // Then earlier photos, oldest first (their messages still name them).
    for i in 0..protect {
        if size(&out) <= budget {
            break;
        }
        out[i].images.clear();
    }
    for i in 0..protect {
        if size(&out) <= budget {
            break;
        }
        if out[i].role == "tool" && out[i].text().len() > 200 {
            out[i].content = Some("[result removed to save space]".into());
        }
    }
    // Then whole exchanges, oldest first, cut at user messages so tool calls keep their results.
    while size(&out) > budget {
        let Some(next_user) = out.iter().skip(1).position(|m| m.role == "user").map(|i| i + 1) else { break };
        if next_user > protect {
            break;
        }
        out.drain(..next_user);
        protect -= next_user;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chats::Item;
    use serde_json::{Value, json};

    /// A stand-in engine: answers each request with the next reply, streamed, and hands back
    /// the requests it got.
    fn engine(replies: Vec<&'static str>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let mut got = Vec::new();
            for reply in replies {
                let (mut socket, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                got.push(serde_json::from_slice::<Value>(&body).unwrap());
                let text = json!({"choices":[{"delta":{"content": reply},"finish_reason":"stop"}]});
                let usage = json!({"choices":[],"usage":{"prompt_tokens":1000,"completion_tokens":50}});
                let events = format!("data: {text}\n\ndata: {usage}\n\ndata: [DONE]\n\n");
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{events}",
                    events.len()
                )
                .unwrap();
            }
            got
        });
        (base, server)
    }

    /// An agent with a 4,000-token context, and a chat of four long exchanges the engine
    /// counted as 3,000 tokens: past the 70% at which it's condensed.
    fn nearly_full(base: String, condense: bool) -> (tempfile::TempDir, Agent, Chat) {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open(dir.path()).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let caps = TemplateCaps { supports_reasoning_effort: true, ..Default::default() };
        let mut agent = Agent::new(ws, Llm::new(base, "test".into()), caps, 4000, libs, Mode::Ask);
        agent.settings.condense = condense;
        let mut chat = Chat::new("m");
        for i in 0..4 {
            chat.messages.push(Message::user(format!("question {i} {}", "q".repeat(1500))));
            let answer = format!("answer {i} {}", "a".repeat(1500));
            chat.messages.push(Message { role: "assistant".into(), content: Some(answer), ..Default::default() });
        }
        chat.context_used = 3000;
        (dir, agent, chat)
    }

    async fn ask(agent: &mut Agent, chat: &mut Chat, input: &str) -> (TurnStats, Vec<Event>) {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let stats = agent.turn(chat, input, &tx, &CancellationToken::new()).await.unwrap();
        drop(tx);
        let mut events = Vec::new();
        while let Some(e) = rx.recv().await {
            events.push(e);
        }
        (stats, events)
    }

    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1];

    #[tokio::test]
    async fn attached_photos_and_files_go_to_the_model() {
        let (base, server) = engine(vec!["A fern.", "Still a fern, from what you said."]);
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open(dir.path()).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let caps = TemplateCaps { supports_reasoning_effort: true, ..Default::default() };
        let mut agent = Agent::new(ws.clone(), Llm::new(base, "test".into()), caps, 32768, libs, Mode::Ask);
        agent.vision = true;
        let mut chat = Chat::new("m");
        let photo = attachments::stage(&ws, "IMG_2041.jpg", JPEG).unwrap();
        let notes = attachments::stage(&ws, "notes.md", b"Found by the creek, in shade.\n").unwrap();
        let attached = attachments::take(&ws, &chat.id, &[photo.id, notes.id]).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        agent.turn_with(&mut chat, "What plant is this?", attached.clone(), &tx, &cancel).await.unwrap();
        // The same chat with a model that can't see.
        agent.vision = false;
        agent.turn(&mut chat, "Is it safe to eat?", &tx, &cancel).await.unwrap();
        drop(tx);
        let requests = server.join().unwrap();

        // The photo went to the engine as an image, before the message and its file's text.
        let parts = requests[0]["messages"][1]["content"].as_array().unwrap();
        assert_eq!(parts[0]["type"], "image_url");
        assert!(parts[0]["image_url"]["url"].as_str().unwrap().starts_with("data:image/jpeg;base64,/9j/"));
        let text = parts[1]["text"].as_str().unwrap();
        assert!(text.starts_with("What plant is this?\n\n[Attached files]\n"), "{text}");
        assert!(text.contains("Photo: IMG_2041.jpg (shown to you)") && text.contains("Found by the creek, in shade."));
        assert_eq!(parts.len(), 2);

        // Kept with the chat by name, not as image data; shown as the person wrote it.
        assert_eq!(chat.attachments.get(&0), Some(&attached));
        assert!(!serde_json::to_string(&chat).unwrap().contains("base64"));
        assert_eq!(chat.transcript()[0], Item::User { text: "What plant is this?".into(), attachments: attached });

        // A model that can't see gets no images.
        let sent = requests[1]["messages"].as_array().unwrap();
        assert!(sent.iter().all(|m| !m["content"].is_array()), "{sent:?}");
        assert_eq!(sent.len(), 4);
    }

    #[test]
    fn earlier_photos_are_left_out_before_earlier_messages() {
        let photos = |text: &str, n: usize| Message {
            images: vec!["data:image/jpeg;base64,x".into(); n],
            ..Message::user(text)
        };
        let answer = Message { role: "assistant".into(), content: Some("A fern.".into()), ..Default::default() };
        let messages = vec![photos("What's this?", 3), answer, photos("And this?", 1)];
        // Room for about two photos.
        let out = fit_context(&messages, 3, 4000);
        assert_eq!(out.len(), 3);
        assert!(out[0].images.is_empty() && out[0].text() == "What's this?");
        assert_eq!(out[2].images.len(), 1);
    }

    #[tokio::test]
    async fn a_nearly_full_chat_is_condensed_before_the_answer() {
        let (base, server) = engine(vec!["- Goal: testing condensing", "The answer."]);
        let (_dir, mut agent, mut chat) = nearly_full(base, true);
        let (stats, events) = ask(&mut agent, &mut chat, "and now?").await;
        let requests = server.join().unwrap();

        // The model was asked to sum up the older exchanges, not the latest one.
        let asked = requests[0]["messages"][1]["content"].as_str().unwrap();
        assert!(asked.contains("<conversation>\nPerson: question 0"), "{asked}");
        assert!(asked.contains("answer 2") && !asked.contains("question 3"), "{asked}");
        let condensed = chat.condensed.clone().unwrap();
        assert_eq!(condensed, Condensed { upto: 6, summary: "- Goal: testing condensing".into() });
        assert!(matches!(&events[0], Event::Condensing));
        assert!(
            matches!(&events[1], Event::Condensed(Some(c)) if c.kept == 1 && c.summary == condensed.summary && c.context_used < 3000)
        );

        // The answer was asked for with the summary in place of the condensed part.
        let sent = requests[1]["messages"].as_array().unwrap();
        let system = sent[0]["content"].as_str().unwrap();
        assert!(system.contains("## Earlier in this chat") && system.ends_with("- Goal: testing condensing\n"));
        let texts: Vec<&str> = sent[1..].iter().map(|m| m["content"].as_str().unwrap()).collect();
        assert!(texts[0].starts_with("question 3") && texts[1].starts_with("answer 3"), "{texts:?}");
        assert_eq!(texts.last(), Some(&"and now?"));
        assert_eq!(texts.len(), 3);

        // The engine's count after the answer replaces the estimate.
        assert_eq!((stats.context_used, chat.context_used), (1050, 1050));
        // The person still sees the whole chat, with a divider where the summary takes over.
        let items = chat.transcript();
        assert_eq!(items[6], Item::Condensed { summary: condensed.summary.clone() });
        assert_eq!(items.len(), 8 + 1 + 2);

        // What fills the context now, for the details view.
        let report = agent.context_report(&chat).unwrap();
        assert_eq!((report.used, report.context, report.condense_at), (1050, 4000, 2800));
        let parts: Vec<&str> = report.parts.iter().map(|p| p.part).collect();
        assert_eq!(parts, ["instructions", "summary", "you", "answers"]);
        let total: u32 = report.parts.iter().map(|p| p.tokens).sum();
        assert!(total.abs_diff(report.used) <= 3, "{total} vs {}", report.used);
        assert_eq!(report.summary.as_deref(), Some("- Goal: testing condensing"));
    }

    #[tokio::test]
    async fn with_condensing_off_the_oldest_parts_are_left_out_instead() {
        let (base, server) = engine(vec!["The answer."]);
        let (_dir, mut agent, mut chat) = nearly_full(base, false);
        let (_, events) = ask(&mut agent, &mut chat, "and now?").await;
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 1);
        assert!(chat.condensed.is_none());
        assert!(!events.iter().any(|e| matches!(e, Event::Condensing | Event::Condensed(_))));
        assert!(!agent.context_report(&chat).unwrap().condense);
    }

    #[tokio::test]
    async fn condensing_can_be_asked_for() {
        let (base, server) = engine(vec!["- Goal: by hand"]);
        let (_dir, agent, mut chat) = nearly_full(base, false);
        assert!(agent.context_report(&chat).unwrap().can_condense);
        let done = agent.condense(&mut chat, &CancellationToken::new()).await.unwrap().unwrap();
        server.join().unwrap();
        assert_eq!(done.summary, "- Goal: by hand");
        assert_eq!(chat.condensed.as_ref().map(|c| c.upto), Some(6));
        // Only the latest exchange is left, so there's nothing more to condense.
        assert!(!agent.context_report(&chat).unwrap().can_condense);
    }

    #[test]
    fn spots_requests_to_search() {
        assert!(asked_to_search("Can you look it up?"));
        assert!(asked_to_search("what does the library say about water"));
        assert!(!asked_to_search("How do I purify water?"));
    }

    #[test]
    fn fit_context_drops_old_material_first() {
        let big = "x".repeat(4000);
        let mut ms = Vec::new();
        for i in 0..10 {
            ms.push(Message::user(format!("question {i}")));
            ms.push(Message::tool("c", big.clone()));
            ms.push(Message { role: "assistant".into(), content: Some(format!("answer {i}")), ..Default::default() });
        }
        ms.push(Message::user("latest"));
        let start = ms.len();
        // Old tool results go first...
        let out = fit_context(&ms, start, 4000);
        assert_eq!(out.len(), ms.len());
        assert!(out[1].text().len() < 100, "the oldest result is cut down");
        assert_eq!(out[28].text().len(), 4000, "recent results stay whole while there's room");
        // ...then whole old exchanges, keeping the latest message.
        let out = fit_context(&ms, start, 60);
        assert_eq!(out.last().unwrap().text(), "latest");
        assert!(out.len() < ms.len());
        assert_eq!(out[0].role, "user");
        let small = fit_context(&ms[..3], 3, 100_000);
        assert_eq!(small.len(), 3);
    }
}
