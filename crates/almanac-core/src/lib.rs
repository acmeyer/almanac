//! The core of Almanac: everything that isn't user interface. The CLI and the desktop app are
//! front ends on this crate.

pub mod access;
pub mod agent;
pub mod attachments;
pub mod bundle;
pub mod chats;
pub mod engine;
pub mod fsutil;
pub mod library;
pub mod llm;
pub mod memory;
pub mod models;
pub mod pack;
pub mod sandbox;
pub mod settings;
pub mod undo;
pub mod voice;
pub mod workspace;
pub mod zim;

pub use workspace::Workspace;

use std::sync::atomic::{AtomicBool, Ordering};

static HELPERS: AtomicBool = AtomicBool::new(false);

/// Programs using this crate call this first thing in `main`, before any threads start. It
/// returns at once, unless the program was started again to act as one of Almanac's helpers:
///
/// - `__sandbox POLICY SCRIPT` (Linux): runs a command in the sandbox (see [`sandbox`]).
/// - `__engine-watch OWNER ENGINE` (macOS): stops the engine if Almanac dies (see [`engine`]).
///
/// Calling it also tells this crate that the program can be started as these helpers.
pub fn run_helper_if_asked() {
    HELPERS.store(true, Ordering::Relaxed);
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("__sandbox") => sandbox::helper_main(args),
        Some("__engine-watch") => engine::watch_main(args),
        _ => {}
    }
}

/// Whether this program can be started as Almanac's helpers (it called [`run_helper_if_asked`]).
#[cfg(target_os = "macos")]
pub(crate) fn helpers_available() -> bool {
    HELPERS.load(Ordering::Relaxed)
}
