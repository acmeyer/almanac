//! What the app holds while it runs: the workspace, the engine, open chats and pending approvals.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use almanac_core::Workspace;
use almanac_core::agent::{Allowances, Decision};
use almanac_core::chats::Chat;
use almanac_core::engine::Engine;
use almanac_core::settings::Mode;
use serde::Serialize;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

pub type Res<T> = Result<T, String>;

/// Turns any error into the message the window shows.
pub trait OrMessage<T> {
    fn msg(self) -> Res<T>;
}

impl<T, E: Into<anyhow::Error>> OrMessage<T> for Result<T, E> {
    fn msg(self) -> Res<T> {
        self.map_err(|e| format!("{:#}", e.into()))
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum EngineState {
    /// No model to load.
    #[default]
    None,
    Loading,
    Ready,
    Error,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct EngineStatus {
    pub state: EngineState,
    pub model: Option<String>,
    pub model_bytes: u64,
    pub error: Option<String>,
    /// The model can use tools (files, commands, library search).
    pub tools: bool,
    /// The model can see photos: its vision projector is loaded.
    pub vision: bool,
    /// It has a vision projector that didn't load.
    pub vision_failed: bool,
    pub context: u32,
    pub log_path: Option<PathBuf>,
}

pub struct Session {
    /// The chat, or None while a turn is working on it.
    pub chat: Option<Chat>,
    pub mode: Mode,
    pub allow: Allowances,
    pub cancel: Option<CancellationToken>,
    /// A new title given while a turn was working on the chat, for when it finishes.
    pub rename: Option<String>,
}

pub struct AppState {
    pub root: PathBuf,
    ws: RwLock<Result<Workspace, String>>,
    pub engine: tokio::sync::Mutex<Option<Engine>>,
    pub status: Mutex<EngineStatus>,
    /// Bumped by each request to (re)start the engine, so a superseded start gives up.
    pub engine_generation: AtomicU64,
    /// Held while an engine starts, so only one model loads at a time.
    pub engine_start: tokio::sync::Mutex<()>,
    /// Cancels the model loading now, when another is asked for.
    pub loading: Mutex<Option<CancellationToken>>,
    pub sessions: Mutex<HashMap<String, Session>>,
    pub approvals: Mutex<HashMap<u64, oneshot::Sender<Decision>>>,
    next_id: AtomicU64,
}

impl AppState {
    pub fn new(root: PathBuf) -> AppState {
        let ws = Workspace::open(&root).map_err(|e| format!("{e:#}"));
        AppState {
            root,
            ws: RwLock::new(ws),
            engine: tokio::sync::Mutex::new(None),
            status: Mutex::new(EngineStatus::default()),
            engine_generation: AtomicU64::new(0),
            engine_start: tokio::sync::Mutex::new(()),
            loading: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            approvals: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// The workspace as it was last read.
    pub fn ws(&self) -> Res<Workspace> {
        self.ws.read().unwrap().clone()
    }

    /// The workspace error, if it couldn't be opened (such as a mistake in settings.toml).
    pub fn ws_error(&self) -> Option<String> {
        self.ws.read().unwrap().as_ref().err().cloned()
    }

    /// Reads the workspace again, after its settings changed.
    pub fn reload(&self) -> Res<Workspace> {
        let ws = Workspace::open(&self.root).map_err(|e| format!("{e:#}"));
        *self.ws.write().unwrap() = ws.clone();
        ws
    }

    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn any_running(&self) -> bool {
        self.sessions.lock().unwrap().values().any(|s| s.cancel.is_some())
    }

    pub fn status(&self) -> EngineStatus {
        self.status.lock().unwrap().clone()
    }
}
