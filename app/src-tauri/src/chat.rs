//! Chats: opening them, and running a turn with its events streamed to the window.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use almanac_core::agent::{Action, Agent, Allowances, Condensation, ContextReport, Decision, Event, TurnStats};
use almanac_core::chats::{self, Chat, ChatSummary, Item};
use almanac_core::library::Libraries;
use almanac_core::settings::{Grant, Mode};
use almanac_core::{Workspace, access::Access};
use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::state::{AppState, OrMessage, Res, Session};

/// A chat as the window shows it.
#[derive(Debug, Clone, Serialize)]
pub struct ChatView {
    pub id: String,
    pub title: String,
    pub workdir: Option<PathBuf>,
    pub grants: Vec<Grant>,
    pub mode: Mode,
    pub model: String,
    pub items: Vec<Item>,
    /// A turn is working on it; its items are in the window already.
    pub running: bool,
    /// Tokens of the model's context the chat filled after its last turn (0: not known yet).
    pub context_used: u32,
}

fn view(chat: &Chat, mode: Mode) -> ChatView {
    ChatView {
        id: chat.id.clone(),
        title: chat.title.clone(),
        workdir: chat.workdir.clone(),
        grants: chat.grants.clone(),
        mode,
        model: chat.model.clone(),
        items: chat.transcript(),
        running: false,
        context_used: chat.context_used,
    }
}

/// What the window hears while a turn runs.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UiEvent {
    Reasoning {
        text: String,
    },
    Text {
        text: String,
    },
    /// What was streamed since the last tool call isn't the answer; it's being asked again.
    Retry {
        why: String,
    },
    ToolStart {
        id: String,
        name: String,
        summary: String,
    },
    ToolEnd {
        id: String,
        name: String,
        ok: bool,
        summary: String,
        change: Option<u64>,
        file: Option<PathBuf>,
    },
    /// The tool call just started needs the person's approval: answer with `answer_approval`.
    Approval {
        id: u64,
        action: Action,
    },
    Notice {
        text: String,
    },
    /// The chat is nearly full: its earlier part is being condensed before the answer.
    Condensing,
    /// Condensing is over: what it did, or null if it didn't (a notice says why).
    Condensed {
        done: Option<Condensation>,
    },
    Done {
        stats: TurnStats,
        title: Option<String>,
    },
    Failed {
        message: String,
    },
}

#[tauri::command]
pub async fn chats_list(state: State<'_, AppState>) -> Res<Vec<ChatSummary>> {
    let ws = state.ws()?;
    tauri::async_runtime::spawn_blocking(move || chats::list(&ws)).await.msg()
}

/// Validate a draft before the first message creates a session.
#[tauri::command]
pub async fn chat_validate_workdir(state: State<'_, AppState>, workdir: Option<PathBuf>, mode: Mode) -> Res<()> {
    set_workdir(&state.ws()?, &mut Chat::new(""), mode, workdir.as_deref())
}

/// A new chat, working in `workdir` if given (granted read-write for this chat). It's saved
/// once something is said in it.
#[tauri::command]
pub async fn chat_create(state: State<'_, AppState>, workdir: Option<PathBuf>, mode: Mode) -> Res<ChatView> {
    let ws = state.ws()?;
    let model = state.status().model.unwrap_or_default();
    let mut chat = Chat::new(&model);
    set_workdir(&ws, &mut chat, mode, workdir.as_deref())?;
    let session = Session { chat: None, mode, allow: Allowances::default(), cancel: None, rename: None };
    let v = view(&chat, session.mode);
    state.sessions.lock().unwrap().insert(chat.id.clone(), Session { chat: Some(chat), ..session });
    Ok(v)
}

#[tauri::command]
pub async fn chat_open(state: State<'_, AppState>, id: String) -> Res<ChatView> {
    let ws = state.ws()?;
    {
        let sessions = state.sessions.lock().unwrap();
        if let Some(s) = sessions.get(&id) {
            return Ok(match &s.chat {
                Some(chat) => view(chat, s.mode),
                None => ChatView {
                    id: id.clone(),
                    title: String::new(),
                    workdir: None,
                    grants: vec![],
                    mode: s.mode,
                    model: String::new(),
                    items: vec![],
                    running: true,
                    context_used: 0,
                },
            });
        }
    }
    let chat = Chat::load(&ws, &id).msg()?;
    let session =
        Session { chat: None, mode: ws.settings.agent.mode, allow: Allowances::default(), cancel: None, rename: None };
    let mut v = view(&chat, session.mode);
    crate::files::fill_files(&ws, &mut v.items);
    state.sessions.lock().unwrap().insert(id, Session { chat: Some(chat), ..session });
    Ok(v)
}

#[tauri::command]
pub async fn chat_delete(state: State<'_, AppState>, id: String) -> Res<()> {
    let ws = state.ws()?;
    if let Some(s) = state.sessions.lock().unwrap().remove(&id)
        && let Some(c) = s.cancel
    {
        c.cancel();
    }
    let saved = ws.chats_dir().join(format!("{id}.json"));
    if saved.exists() {
        chats::delete(&ws, &id).msg()?;
    }
    Ok(())
}

#[tauri::command]
pub async fn chat_rename(state: State<'_, AppState>, id: String, title: String) -> Res<()> {
    let ws = state.ws()?;
    let title = title.trim().to_owned();
    if title.is_empty() {
        return Err("A title can't be empty.".into());
    }
    let mut sessions = state.sessions.lock().unwrap();
    if let Some(s) = sessions.get_mut(&id) {
        match s.chat.as_mut() {
            Some(chat) => {
                chat.title = title;
                if !chat.messages.is_empty() {
                    chat.save(&ws).msg()?;
                }
            }
            // Answering: the turn saves the chat when it ends, so the title waits for that.
            None => s.rename = Some(title),
        }
        return Ok(());
    }
    drop(sessions);
    chats::rename(&ws, &id, &title).msg()
}

/// The chat as the app holds it, if it's open, and whether an answer is working on it now.
fn held(state: &AppState, id: &str) -> (Option<Chat>, bool) {
    match state.sessions.lock().unwrap().get(id) {
        Some(s) => (s.chat.clone(), s.chat.is_none()),
        None => (None, false),
    }
}

/// The name to suggest for saving chat `id`: its title, made safe for a file name.
#[tauri::command]
pub async fn chat_export_name(state: State<'_, AppState>, id: String) -> Res<String> {
    let ws = state.ws()?;
    let title = match held(&state, &id).0 {
        Some(chat) => chat.display_title(),
        None => Chat::load(&ws, &id).map(|c| c.display_title()).unwrap_or_else(|_| chats::UNTITLED.into()),
    };
    Ok(format!("{}.md", chats::safe_file_name(&title)))
}

/// Saves chat `id` at `path`: as Markdown, or as Almanac's own JSON when the name ends in .json.
#[tauri::command]
pub async fn chat_export(state: State<'_, AppState>, id: String, path: PathBuf) -> Res<()> {
    let ws = state.ws()?;
    let (open, answering) = held(&state, &id);
    let now = chrono::Local::now().naive_local();
    tauri::async_runtime::spawn_blocking(move || {
        // While it answers, the copy on disk is from before this answer; a new chat has none yet.
        if answering && !ws.chats_dir().join(format!("{id}.json")).exists() {
            return Err("Wait for the answer to finish, then export the chat.".to_owned());
        }
        chats::export(&ws, &id, open.as_ref(), &path, now).msg()
    })
    .await
    .msg()?
}

/// Saves every chat in a new folder in `dir` (see `chats::export_all`), and returns the folder.
#[tauri::command]
pub async fn chats_export_all(state: State<'_, AppState>, dir: PathBuf) -> Res<String> {
    let ws = state.ws()?;
    let open: HashMap<String, Chat> =
        state.sessions.lock().unwrap().iter().filter_map(|(id, s)| Some((id.clone(), s.chat.clone()?))).collect();
    let now = chrono::Local::now().naive_local();
    let folder =
        tauri::async_runtime::spawn_blocking(move || chats::export_all(&ws, &dir, &open, now)).await.msg()?.msg()?;
    Ok(folder.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn chat_set_mode(state: State<'_, AppState>, id: String, mode: Mode) -> Res<()> {
    let ws = state.ws()?;
    let mut sessions = state.sessions.lock().unwrap();
    let s = sessions.get_mut(&id).ok_or("That chat isn't open.")?;
    s.change_mode(&ws, mode)
}

/// Sets (or, with None, clears) the folder a chat works in.
#[tauri::command]
pub async fn chat_set_workdir(state: State<'_, AppState>, id: String, workdir: Option<PathBuf>) -> Res<ChatView> {
    let ws = state.ws()?;
    let mut sessions = state.sessions.lock().unwrap();
    let s = sessions.get_mut(&id).ok_or("That chat isn't open.")?;
    s.change_workdir(&ws, workdir.as_deref())
}

impl Session {
    fn change_mode(&mut self, ws: &Workspace, mode: Mode) -> Res<()> {
        let chat = self.chat.as_ref().ok_or("Wait for the answer to finish first.")?;
        Access::new(ws, &chat.grants, mode).msg()?;
        if self.mode != mode {
            self.allow = Allowances::default();
            self.mode = mode;
        }
        Ok(())
    }

    fn change_workdir(&mut self, ws: &Workspace, dir: Option<&Path>) -> Res<ChatView> {
        let chat = self.chat.as_mut().ok_or("Wait for the answer to finish first.")?;
        set_workdir(ws, chat, self.mode, dir)?;
        self.allow = Allowances::default();
        Ok(view(chat, self.mode))
    }
}

fn set_workdir(ws: &Workspace, chat: &mut Chat, mode: Mode, dir: Option<&Path>) -> Res<()> {
    // Keep the old folder and approvals if the new grant is invalid or can't be saved.
    let mut grants = chat.grants.clone();
    if let Some(old) = &chat.workdir {
        grants.retain(|g| g.path != old.to_string_lossy());
    }
    let mut workdir = None;
    if let Some(dir) = dir {
        let real = dunce::canonicalize(dir).map_err(|_| format!("{} doesn't exist", dir.display()))?;
        if !real.is_dir() {
            return Err(format!("{} isn't a folder", dir.display()));
        }
        let path = real.to_string_lossy().to_string();
        match grants.iter_mut().find(|g| g.path == path) {
            Some(g) => g.write = true,
            None => grants.push(Grant { path, write: true, network: false }),
        }
        workdir = Some(real);
    }
    Access::new(ws, &grants, mode).msg()?;
    let old_dir = std::mem::replace(&mut chat.workdir, workdir);
    let old_grants = std::mem::replace(&mut chat.grants, grants);
    if !chat.messages.is_empty()
        && let Err(e) = chat.save(ws)
    {
        chat.workdir = old_dir;
        chat.grants = old_grants;
        return Err(format!("{e:#}"));
    }
    Ok(())
}

#[tauri::command]
pub async fn stop_turn(state: State<'_, AppState>, id: String) -> Res<()> {
    if let Some(c) = state.sessions.lock().unwrap().get(&id).and_then(|s| s.cancel.clone()) {
        c.cancel();
    }
    Ok(())
}

#[tauri::command]
pub async fn answer_approval(
    state: State<'_, AppState>,
    id: u64,
    decision: String,
    message: Option<String>,
) -> Res<()> {
    let reply = state.approvals.lock().unwrap().remove(&id).ok_or("That request has already been answered.")?;
    let decision = match decision.as_str() {
        "once" => Decision::Once,
        "always" => Decision::Always,
        _ => Decision::Deny(message.filter(|m| !m.trim().is_empty())),
    };
    let _ = reply.send(decision);
    Ok(())
}

/// An agent for working on a chat outside a turn.
async fn agent(state: &AppState, mode: Mode) -> Res<Agent> {
    let ws = state.ws()?;
    let (llm, caps, context, vision) = {
        let engine = state.engine.lock().await;
        let e = engine.as_ref().ok_or("The model isn't loaded yet.")?;
        (e.llm.clone(), e.caps.clone(), e.context, e.vision)
    };
    let libs = {
        let ws = ws.clone();
        tauri::async_runtime::spawn_blocking(move || Libraries::open(&ws, None)).await.msg()?.msg()?
    };
    let mut agent = Agent::new(ws, llm, caps, context, libs, mode);
    agent.vision = vision;
    Ok(agent)
}

/// What fills chat `id`'s context.
#[tauri::command]
pub async fn chat_context(state: State<'_, AppState>, id: String) -> Res<ContextReport> {
    let (chat, mode) = {
        let sessions = state.sessions.lock().unwrap();
        let s = sessions.get(&id).ok_or("That chat isn't open.")?;
        (s.chat.clone().ok_or("It's still answering.")?, s.mode)
    };
    agent(&state, mode).await?.context_report(&chat).msg()
}

/// Condenses chat `id` now (see `Agent::condense`), and returns it as it's shown now.
#[tauri::command]
pub async fn chat_condense(state: State<'_, AppState>, id: String) -> Res<ChatView> {
    let ws = state.ws()?;
    let cancel = CancellationToken::new();
    let (mut chat, mode) = {
        let mut sessions = state.sessions.lock().unwrap();
        let s = sessions.get_mut(&id).ok_or("That chat isn't open.")?;
        let chat = s.chat.take().ok_or("It's still answering.")?;
        s.cancel = Some(cancel.clone());
        (chat, s.mode)
    };
    let result = async { agent(&state, mode).await?.condense(&mut chat, &cancel).await.msg() }.await;
    let v = {
        let mut sessions = state.sessions.lock().unwrap();
        let Some(s) = sessions.get_mut(&id) else {
            return Err("That chat was deleted.".into());
        };
        let renamed = s.rename.take();
        if let Some(t) = &renamed {
            chat.title = t.clone();
        }
        if renamed.is_some() || matches!(result, Ok(Some(_))) {
            let _ = chat.save(&ws);
        }
        let v = view(&chat, s.mode);
        s.chat = Some(chat);
        s.cancel = None;
        v
    };
    match result {
        Ok(Some(_)) => Ok(v),
        Ok(None) if cancel.is_cancelled() => Ok(v),
        Ok(None) => Err("There's nothing to condense yet: the chat is short enough to keep as it is.".into()),
        Err(e) => Err(format!("Couldn't condense this chat: {e}")),
    }
}

/// Answers `text` in chat `id`. Progress arrives on `on_event`, ending with `done` or `failed`.
#[tauri::command]
pub async fn send_message(
    state: State<'_, AppState>,
    id: String,
    text: String,
    attachments: Vec<String>,
    on_event: Channel<UiEvent>,
) -> Res<()> {
    let text = text.trim().to_owned();
    if text.is_empty() {
        return Ok(());
    }
    let ws = state.ws()?;
    let (llm, caps, context, model, vision) = {
        let engine = state.engine.lock().await;
        let e = engine.as_ref().ok_or("The model isn't loaded yet.")?;
        (e.llm.clone(), e.caps.clone(), e.context, e.model.name.clone(), e.vision)
    };
    let cancel = CancellationToken::new();
    let (mut chat, mode, allow) = {
        let mut sessions = state.sessions.lock().unwrap();
        let s = sessions.get_mut(&id).ok_or("That chat isn't open.")?;
        let chat = s.chat.take().ok_or("It's still answering.")?;
        s.cancel = Some(cancel.clone());
        (chat, s.mode, s.allow.clone())
    };
    if chat.model.is_empty() {
        chat.model = model;
    }
    let first = !chat.messages.iter().any(|m| m.role == "user");
    let mut approvals: Vec<u64> = Vec::new();

    let outcome: Result<(TurnStats, Allowances), String> = async {
        // Kept with the chat from here on.
        let attached = {
            let (ws, chat_id) = (ws.clone(), chat.id.clone());
            tauri::async_runtime::spawn_blocking(move || almanac_core::attachments::take(&ws, &chat_id, &attachments))
                .await
                .msg()?
                .msg()?
        };
        let libs = {
            let ws = ws.clone();
            tauri::async_runtime::spawn_blocking(move || Libraries::open(&ws, None)).await.msg()?.msg()?
        };
        let mut agent = Agent::new(ws.clone(), llm, caps, context, libs, mode);
        agent.allow = allow;
        agent.vision = vision;
        let (tx, mut rx) = mpsc::unbounded_channel();
        let result = {
            let turn = agent.turn_with(&mut chat, &text, attached, &tx, &cancel);
            tokio::pin!(turn);
            loop {
                tokio::select! {
                    r = &mut turn => break r,
                    Some(ev) = rx.recv() => forward(&state, ev, &on_event, &mut approvals),
                }
            }
        };
        while let Ok(ev) = rx.try_recv() {
            forward(&state, ev, &on_event, &mut approvals);
        }
        let stats = result.msg()?;
        if first
            && !stats.cancelled
            && chat.title == chat.provisional_title()
            && let Some(t) = agent.make_title(&chat).await
        {
            chat.title = t;
            let _ = chat.save(&ws);
        }
        Ok((stats, agent.allow.clone()))
    }
    .await;

    // Requests nobody answered are refused (their senders dropped).
    {
        let mut pending = state.approvals.lock().unwrap();
        for a in approvals {
            pending.remove(&a);
        }
    }
    let title = {
        let mut sessions = state.sessions.lock().unwrap();
        match sessions.get_mut(&id) {
            Some(s) => {
                if s.mode == mode
                    && let Ok((_, allow)) = &outcome
                {
                    s.allow = allow.clone();
                }
                if let Some(t) = s.rename.take() {
                    chat.title = t;
                    if !chat.messages.is_empty() {
                        let _ = chat.save(&ws);
                    }
                }
                let title = chat.title.clone();
                s.chat = Some(chat);
                s.cancel = None;
                title
            }
            None => {
                // Deleted while it answered: the turn saved it on the way out.
                let _ = chats::delete(&ws, &id);
                return Ok(());
            }
        }
    };
    let _ = match outcome {
        Ok((stats, _)) => on_event.send(UiEvent::Done { stats, title: Some(title) }),
        Err(message) => on_event.send(UiEvent::Failed { message }),
    };
    Ok(())
}

fn forward(state: &AppState, ev: Event, out: &Channel<UiEvent>, approvals: &mut Vec<u64>) {
    let ui = match ev {
        Event::Reasoning(text) => UiEvent::Reasoning { text },
        Event::Text(text) => UiEvent::Text { text },
        Event::Retry(why) => UiEvent::Retry { why },
        Event::ToolStart { id, name, summary } => UiEvent::ToolStart { id, name, summary },
        Event::ToolEnd { id, name, ok, summary, change, file } => {
            UiEvent::ToolEnd { id, name, ok, summary, change, file }
        }
        Event::Notice(text) => UiEvent::Notice { text },
        Event::Condensing => UiEvent::Condensing,
        Event::Condensed(done) => UiEvent::Condensed { done },
        Event::Approval(req) => {
            let id = state.next_id();
            state.approvals.lock().unwrap().insert(id, req.reply);
            approvals.push(id);
            UiEvent::Approval { id, action: req.action }
        }
    };
    let _ = out.send(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_changes_validate_before_replacing_approvals() {
        let home = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let project = home.path().join("project");
        let docs = project.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        ws.settings.grants.push(Grant { path: docs.to_string_lossy().into(), write: false, network: false });
        let mut session = Session {
            chat: Some(Chat::new("")),
            mode: Mode::Ask,
            allow: Allowances::default(),
            cancel: None,
            rename: None,
        };
        let old = session.change_workdir(&ws, Some(&docs)).unwrap();
        session.allow = Allowances { commands: true, writes: true };
        assert!(session.change_workdir(&ws, Some(&project)).is_err());
        let chat = session.chat.as_ref().unwrap();
        assert_eq!(chat.grants, old.grants);
        assert_eq!(chat.workdir, old.workdir);
        assert!(session.allow.commands && session.allow.writes);

        session.change_mode(&ws, Mode::ReadOnly).unwrap();
        assert!(!session.allow.commands && !session.allow.writes);
        session.allow = Allowances { commands: true, writes: true };
        session.change_workdir(&ws, Some(&project)).unwrap();
        assert!(!session.allow.commands && !session.allow.writes);
        assert!(session.change_mode(&ws, Mode::Auto).is_err());
        assert_eq!(session.mode, Mode::ReadOnly);
        session.change_workdir(&ws, None).unwrap();
        session.change_mode(&ws, Mode::Auto).unwrap();

        session.chat = None; // An answer is in progress.
        assert!(session.change_mode(&ws, Mode::Ask).is_err());
        assert_eq!(session.mode, Mode::Auto);
        assert!(session.change_workdir(&ws, None).is_err());
    }
}
