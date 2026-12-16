//! Everything else the window asks for: app info, models, settings, folders, libraries, memory.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use almanac_core::fsutil;
use almanac_core::library::{self, Kind, Libraries, SyncProgress};
use almanac_core::settings::{Grant, Mode, SettingsEditor, Theme};
use almanac_core::undo::Undo;
use almanac_core::{models, sandbox};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};

use crate::engine;
use crate::state::{AppState, EngineStatus, OrMessage, Res};

#[derive(Debug, Serialize)]
pub struct AppInfo {
    /// The app's version: the workspace's, which is also what the updater compares.
    pub version: String,
    pub platform: &'static str,
    /// Almanac's folder.
    pub root: PathBuf,
    /// Why the folder couldn't be opened, such as a mistake in settings.toml.
    pub error: Option<String>,
    pub sandbox: &'static str,
    pub engine: EngineStatus,
}

#[tauri::command]
pub async fn app_info(app: AppHandle, state: State<'_, AppState>) -> Res<AppInfo> {
    Ok(AppInfo {
        version: app.package_info().version.to_string(),
        platform: std::env::consts::OS,
        root: state.root.clone(),
        error: state.ws_error(),
        sandbox: match sandbox::kind() {
            sandbox::Kind::Seatbelt => "seatbelt",
            sandbox::Kind::Landlock => "landlock",
            sandbox::Kind::None => "none",
        },
        engine: state.status(),
    })
}

/// Reads Almanac's folder and settings again, and restarts the engine.
#[tauri::command]
pub async fn reload(app: AppHandle, state: State<'_, AppState>) -> Res<AppInfo> {
    state.reload()?;
    apply_theme(&app, state.ws()?.settings.app.theme);
    engine::spawn_restart(&app, String::new());
    app_info(app, state).await
}

// Models

#[derive(Debug, Serialize)]
pub struct ModelView {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub vision: bool,
    /// Linked from elsewhere (such as an external drive) rather than copied in.
    pub linked: bool,
    /// A catalog model that can't see images yet: its id and the size of the part that lets it.
    pub add_vision: Option<(String, u64)>,
}

fn model_view(m: models::ModelFile) -> ModelView {
    let linked = std::fs::symlink_metadata(&m.path).is_ok_and(|md| md.file_type().is_symlink());
    ModelView { name: m.name, path: m.path, bytes: m.bytes, vision: m.mmproj.is_some(), linked, add_vision: None }
}

#[tauri::command]
pub async fn models_list(state: State<'_, AppState>) -> Res<Vec<ModelView>> {
    let ws = state.ws()?;
    let catalog = models::catalog::Catalog::built_in();
    Ok(models::list(&ws)
        .into_iter()
        .map(|m| {
            let add_vision = catalog
                .models
                .iter()
                .find(|c| c.stem().eq_ignore_ascii_case(&m.name) && c.vision_missing(&ws))
                .map(|c| (c.id.clone(), c.vision.as_ref().map_or(0, |v| v.size)));
            ModelView { add_vision, ..model_view(m) }
        })
        .collect())
}

/// Adds a model (copied, or linked where it is) and switches to it.
#[tauri::command]
pub async fn model_add(app: AppHandle, state: State<'_, AppState>, path: PathBuf, link: bool) -> Res<ModelView> {
    let ws = state.ws()?;
    let m = tauri::async_runtime::spawn_blocking(move || models::add(&ws, &path, link)).await.msg()?.msg()?;
    use_model(&app, &state, &m.name)?;
    Ok(model_view(m))
}

#[tauri::command]
pub async fn model_use(app: AppHandle, state: State<'_, AppState>, name: String) -> Res<()> {
    use_model(&app, &state, &name)
}

pub(crate) fn use_model(app: &AppHandle, state: &AppState, name: &str) -> Res<()> {
    if state.any_running() {
        return Err("Wait for the answer to finish, or stop it, before changing models.".into());
    }
    let ws = state.ws()?;
    let mut ed = SettingsEditor::open(&ws.settings_path()).msg()?;
    ed.set_str(None, "model", name);
    ed.save().msg()?;
    state.reload()?;
    engine::spawn_restart(app, name.to_owned());
    Ok(())
}

/// Loads the model again (after an error, or to free its memory and start fresh).
#[tauri::command]
pub async fn engine_restart(app: AppHandle, state: State<'_, AppState>) -> Res<()> {
    if state.any_running() {
        return Err("Wait for the answer to finish, or stop it, first.".into());
    }
    engine::spawn_restart(&app, String::new());
    Ok(())
}

// Settings

#[derive(Debug, Serialize)]
pub struct SettingsView {
    pub model: String,
    pub models_dir: PathBuf,
    pub mode: Mode,
    pub reasoning: String,
    pub context: u32,
    pub condense: bool,
    pub command_timeout: u64,
    pub theme: Theme,
    pub check_for_updates: bool,
    pub notify: bool,
    pub settings_path: PathBuf,
}

#[tauri::command]
pub async fn settings_get(state: State<'_, AppState>) -> Res<SettingsView> {
    let ws = state.ws()?;
    Ok(SettingsView {
        model: ws.settings.model.clone(),
        models_dir: ws.models_dir(),
        mode: ws.settings.agent.mode,
        reasoning: ws.settings.agent.reasoning.clone(),
        context: ws.settings.engine.context,
        condense: ws.settings.agent.condense,
        command_timeout: ws.settings.agent.command_timeout,
        theme: ws.settings.app.theme,
        check_for_updates: ws.settings.app.check_for_updates,
        notify: ws.settings.app.notify,
        settings_path: ws.settings_path(),
    })
}

/// Changes one setting. Settings the engine starts with (thinking, context) restart it.
#[tauri::command]
pub async fn settings_set(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    value: serde_json::Value,
) -> Res<SettingsView> {
    let ws = state.ws()?;
    let mut ed = SettingsEditor::open(&ws.settings_path()).msg()?;
    let text = value.as_str().unwrap_or_default().to_owned();
    let mut restart = false;
    let mut theme = None;
    match key.as_str() {
        "theme" => {
            let t: Theme = text.parse().map_err(|_| format!("{text} isn't a theme"))?;
            ed.set_str(Some("app"), "theme", &t.to_string());
            theme = Some(t);
        }
        "check_for_updates" => {
            let on = value.as_bool().ok_or("Checking for updates is on or off.")?;
            ed.set(Some("app"), "check_for_updates", on);
        }
        "notify" => {
            let on = value.as_bool().ok_or("Notifications are on or off.")?;
            ed.set(Some("app"), "notify", on);
        }
        "condense" => {
            let on = value.as_bool().ok_or("Condensing is on or off.")?;
            ed.set(Some("agent"), "condense", on);
        }
        "mode" => {
            let mode: Mode = text.parse().map_err(|_| format!("{text} isn't a mode"))?;
            ed.set_str(Some("agent"), "mode", &mode.to_string());
        }
        "reasoning" => {
            if !["off", "short", "medium", "long", "unlimited"].contains(&text.as_str()) {
                return Err(format!("{text} isn't a thinking level"));
            }
            ed.set_str(Some("agent"), "reasoning", &text);
            restart = true;
        }
        "context" => {
            let n = value.as_i64().ok_or("The context size must be a number.")?;
            if !(2048..=1_048_576).contains(&n) {
                return Err("The context size must be between 2,048 and 1,048,576 tokens.".into());
            }
            ed.set(Some("engine"), "context", n);
            restart = true;
        }
        "command_timeout" => {
            let n = value.as_i64().ok_or("The time limit must be a number of seconds.")?;
            if !(5..=86_400).contains(&n) {
                return Err("The time limit must be between 5 seconds and a day.".into());
            }
            ed.set(Some("agent"), "command_timeout", n);
        }
        "models_dir" => {
            let dir = PathBuf::from(&text);
            if !dir.is_dir() {
                return Err(format!("{text} isn't a folder"));
            }
            ed.set_str(None, "models_dir", &text);
        }
        _ => return Err(format!("unknown setting {key}")),
    }
    if restart && state.any_running() {
        return Err("Wait for the answer to finish, or stop it, before changing this.".into());
    }
    ed.save().msg()?;
    state.reload()?;
    if restart {
        engine::spawn_restart(&app, String::new());
    }
    if let Some(t) = theme {
        apply_theme(&app, t);
    }
    settings_get(state).await
}

/// Gives the app the chosen look. It's set on the windows rather than in the page, so native
/// parts (dialogs, menus, scrollbars) match, and the page follows through `prefers-color-scheme`.
pub fn apply_theme(app: &AppHandle, theme: Theme) {
    app.set_theme(match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    });
}

// Folders the assistant may use in every chat

#[tauri::command]
pub async fn grants_list(state: State<'_, AppState>) -> Res<Vec<Grant>> {
    Ok(state.ws()?.settings.grants)
}

#[tauri::command]
pub async fn grant_set(state: State<'_, AppState>, path: PathBuf, write: bool, network: bool) -> Res<Vec<Grant>> {
    let ws = state.ws()?;
    let grant = almanac_core::access::check_grant(&ws, &path, write, network).msg()?;
    let mut ed = SettingsEditor::open(&ws.settings_path()).msg()?;
    ed.upsert_grant(&grant);
    ed.save().msg()?;
    Ok(state.reload()?.settings.grants)
}

#[tauri::command]
pub async fn grant_remove(state: State<'_, AppState>, path: String) -> Res<Vec<Grant>> {
    let ws = state.ws()?;
    let mut ed = SettingsEditor::open(&ws.settings_path()).msg()?;
    ed.remove_grant(&path);
    ed.save().msg()?;
    Ok(state.reload()?.settings.grants)
}

// Memory and undo

#[tauri::command]
pub async fn memory_get(state: State<'_, AppState>) -> Res<String> {
    let ws = state.ws()?;
    Ok(std::fs::read_to_string(ws.memory_path()).unwrap_or_default())
}

#[tauri::command]
pub async fn memory_set(state: State<'_, AppState>, text: String) -> Res<()> {
    let ws = state.ws()?;
    let mut text = text;
    if !text.ends_with('\n') {
        text.push('\n');
    }
    fsutil::write_atomic(&ws.memory_path(), text.as_bytes()).msg()
}

/// Undoes a file change the assistant made. Returns the file's path.
#[tauri::command]
pub async fn undo_change(state: State<'_, AppState>, id: u64) -> Res<PathBuf> {
    let ws = state.ws()?;
    let change = Undo::new(&ws.state_dir()).undo(id).msg()?;
    Ok(change.path)
}

// Libraries

#[derive(Debug, Serialize)]
pub struct LibraryView {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub kind: Kind,
    pub docs: i64,
    /// Folders it follows (libraries of your files).
    pub folders: Vec<PathBuf>,
    /// Where files added to it directly are kept.
    pub files_dir: Option<PathBuf>,
    /// Almanac's own notes and artifacts, newest first (its own library only).
    pub files: Vec<crate::files::FileView>,
}

fn libraries(ws: &almanac_core::Workspace) -> anyhow::Result<Vec<LibraryView>> {
    let libs = Libraries::open(ws, None)?;
    let infos = library::list(ws)?;
    Ok(libs
        .summaries()
        .into_iter()
        .map(|s| {
            let info = infos.iter().find(|l| l.slug == s.slug && l.kind == s.kind);
            let files = s.kind == Kind::Files;
            LibraryView {
                folders: info.filter(|_| files).map(|l| l.folders.clone()).unwrap_or_default(),
                files_dir: info.filter(|_| files).map(|l| l.files_dir()),
                slug: s.slug,
                name: s.name,
                description: s.description,
                kind: s.kind,
                files: if s.kind == Kind::Workspace { crate::files::workspace_files(ws) } else { Vec::new() },
                docs: s.docs,
            }
        })
        .collect())
}

#[tauri::command]
pub async fn libraries_list(state: State<'_, AppState>) -> Res<Vec<LibraryView>> {
    let ws = state.ws()?;
    tauri::async_runtime::spawn_blocking(move || libraries(&ws)).await.msg()?.msg()
}

/// Creates a library of the person's files. Index it with `library_sync`.
#[tauri::command]
pub async fn library_create(
    state: State<'_, AppState>,
    name: String,
    description: String,
    folders: Vec<PathBuf>,
) -> Res<String> {
    let ws = state.ws()?;
    if name.trim().is_empty() {
        return Err("Give the library a name.".into());
    }
    let lib = library::create(&ws, name.trim(), description.trim(), &folders).msg()?;
    Ok(lib.slug)
}

#[tauri::command]
pub async fn library_add_folder(state: State<'_, AppState>, slug: String, folder: PathBuf) -> Res<()> {
    let ws = state.ws()?;
    let lib = library::find(&ws, &slug).msg()?;
    library::add_folder(&ws, &lib, &folder).msg()?;
    Ok(())
}

/// Copies files into a library. Returns how many were added.
#[tauri::command]
pub async fn library_import(state: State<'_, AppState>, slug: String, files: Vec<PathBuf>) -> Res<usize> {
    let ws = state.ws()?;
    let lib = library::find(&ws, &slug).msg()?;
    let added = tauri::async_runtime::spawn_blocking(move || library::import_files(&lib, &files)).await.msg()?.msg()?;
    Ok(added.len())
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SyncEvent {
    Reading { path: PathBuf, done: usize },
    Failed { path: PathBuf, error: String },
}

#[derive(Debug, Serialize)]
pub struct SyncReportView {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub failed: Vec<(PathBuf, String)>,
}

/// Brings a library's index up to date with its files, reporting progress on `on_progress`.
#[tauri::command]
pub async fn library_sync(
    state: State<'_, AppState>,
    slug: String,
    on_progress: Channel<SyncEvent>,
) -> Res<SyncReportView> {
    let ws = state.ws()?;
    let lib = library::find(&ws, &slug).msg()?;
    let report = tauri::async_runtime::spawn_blocking(move || {
        let mut done = 0;
        let mut last = Instant::now() - Duration::from_secs(1);
        library::sync(&lib, |p| match p {
            SyncProgress::Reading(path) => {
                done += 1;
                // A few updates a second is plenty.
                if last.elapsed() > Duration::from_millis(120) {
                    last = Instant::now();
                    let _ = on_progress.send(SyncEvent::Reading { path, done });
                }
            }
            SyncProgress::Failed(path, error) => {
                let _ = on_progress.send(SyncEvent::Failed { path, error });
            }
        })
    })
    .await
    .msg()?
    .msg()?;
    Ok(SyncReportView {
        added: report.added,
        updated: report.updated,
        removed: report.removed,
        unchanged: report.unchanged,
        failed: report.failed,
    })
}

#[tauri::command]
pub async fn library_remove(state: State<'_, AppState>, slug: String) -> Res<()> {
    let ws = state.ws()?;
    let lib = library::find(&ws, &slug).msg()?;
    if lib.kind == Kind::Workspace {
        return Err("Almanac's own notes can't be removed.".into());
    }
    library::remove(&lib).msg()
}

// The system

/// Shows a file or folder in Finder (Explorer, or the file manager).
#[tauri::command]
pub async fn reveal(path: PathBuf) -> Res<()> {
    tauri_plugin_opener::reveal_item_in_dir(&path).msg()
}

/// Report progress in debug builds and explicit updater test builds only.
#[cfg(any(debug_assertions, selftest_update))]
#[tauri::command]
pub fn selftest_report(app: AppHandle, line: String, passed: Option<bool>) {
    eprintln!("[selftest] {line}");
    if let Some(passed) = passed {
        app.exit(if passed { 0 } else { 1 });
    }
}
