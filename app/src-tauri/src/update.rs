//! Updates: asking for a newer version of the app, downloading it and installing it.
//!
//! Almanac goes online for this only when the person asks (Settings → Updates), or when they
//! have turned on checking at startup. The feed is `latest.json` on the newest GitHub release.
//! Each download is checked against the signing key built into the app before it's installed.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

use crate::state::{AppState, OrMessage, Res};

/// The update found by the last check, ready to install.
#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Debug, Serialize)]
pub struct UpdateView {
    pub version: String,
    pub current: String,
    /// What's new, from the release.
    pub notes: String,
    /// When it was published (YYYY-MM-DD).
    pub date: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UpdateEvent {
    Downloading { done: u64, total: Option<u64> },
    Installing,
}

fn message(e: Error) -> String {
    match e {
        Error::Reqwest(_) | Error::Network(_) => {
            "Couldn't reach GitHub to check for updates. Check the internet connection and try again.".into()
        }
        Error::ReleaseNotFound => "Couldn't read the list of versions on GitHub. Try again later.".into(),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => {
            "There's a newer version, but not yet for this kind of computer. Try again later.".into()
        }
        Error::Minisign(_) | Error::Base64(_) | Error::SignatureUtf8(_) => {
            "The download isn't signed with Almanac's key, so it wasn't installed.".into()
        }
        e => e.to_string(),
    }
}

/// Asks whether there's a newer version. None when this is the newest.
#[tauri::command]
pub async fn update_check(app: AppHandle, pending: State<'_, Pending>) -> Res<Option<UpdateView>> {
    let updater = app
        .updater_builder()
        // The Windows installer closes the app without the usual goodbyes: stop the engine first.
        .on_before_exit(almanac_core::engine::stop_all_now)
        .build()
        .map_err(message)?;
    let update = updater.check().await.map_err(message)?;
    let view = update.as_ref().map(|u| UpdateView {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone().unwrap_or_default(),
        date: u.date.map(|d| d.date().to_string()),
    });
    *pending.0.lock().unwrap() = update;
    Ok(view)
}

/// Downloads the update found by the last check and installs it. On macOS and Linux it takes
/// effect when the app restarts; on Windows the installer closes the app and opens it again.
#[tauri::command]
pub async fn update_install(
    state: State<'_, AppState>,
    pending: State<'_, Pending>,
    on_progress: Channel<UpdateEvent>,
) -> Res<()> {
    let update = pending.0.lock().unwrap().clone().ok_or("Check for updates first.")?;
    if cfg!(windows) && state.any_running() {
        return Err("Wait for the answer to finish, or stop it, first: the installer closes Almanac.".into());
    }
    let mut done = 0u64;
    let mut last = Instant::now() - Duration::from_secs(1);
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                // A few updates a second is plenty.
                if last.elapsed() > Duration::from_millis(120) {
                    last = Instant::now();
                    let _ = on_progress.send(UpdateEvent::Downloading { done, total });
                }
            },
            || {},
        )
        .await
        .map_err(message)?;
    let _ = on_progress.send(UpdateEvent::Installing);
    tauri::async_runtime::spawn_blocking(move || update.install(bytes)).await.msg()?.map_err(message)?;
    *pending.0.lock().unwrap() = None;
    Ok(())
}

/// Restarts the app, after an update is installed. The engine stops on the way out.
#[tauri::command]
pub fn app_restart(app: AppHandle, state: State<'_, AppState>) -> Res<()> {
    if state.any_running() {
        return Err("Wait for the answer to finish, or stop it, first.".into());
    }
    app.request_restart();
    Ok(())
}

/// Opens a Mac app again, in front, as the last step of a restart, and exits. Tauri's own restart
/// opens it in the background, and macOS won't let one opened that way come forward: its
/// window stays behind the other apps', as if it never reopened. Returns only if it can't (a
/// development build isn't an app bundle), which leaves the restart to Tauri.
pub fn reopen_in_front(app: &AppHandle) {
    use std::process::{Command, Stdio};
    let Ok(exe) = tauri::process::current_binary(&app.env()) else { return };
    let Some(bundle) = app_bundle(&exe) else { return };
    let opened = Command::new("/usr/bin/open")
        .arg("-n") // a new copy: this one is still running
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if opened.is_ok_and(|s| s.success()) {
        app.cleanup_before_exit();
        std::process::exit(0);
    }
}

/// The app bundle a program is the main program of: `Almanac.app` for
/// `Almanac.app/Contents/MacOS/almanac-app`.
fn app_bundle(exe: &std::path::Path) -> Option<&std::path::Path> {
    let macos = exe.parent().filter(|p| p.ends_with("Contents/MacOS"))?;
    macos.ancestors().nth(2).filter(|p| p.extension().is_some_and(|e| e == "app"))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::app_bundle;

    #[test]
    fn finds_the_app_to_reopen() {
        let bundle = |exe: &'static str| app_bundle(Path::new(exe));
        assert_eq!(
            bundle("/Applications/Almanac.app/Contents/MacOS/almanac-app"),
            Some(Path::new("/Applications/Almanac.app"))
        );
        assert_eq!(bundle("/src/almanac/target/debug/almanac-app"), None);
        assert_eq!(bundle("/src/almanac/Contents/MacOS/almanac-app"), None);
        assert_eq!(bundle("almanac-app"), None);
    }
}
