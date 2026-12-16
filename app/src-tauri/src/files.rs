//! Files the assistant wrote: opening them from a chat, and listing Almanac's own notes and
//! artifacts on the Libraries page.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use almanac_core::Workspace;
use almanac_core::chats::Item;
use almanac_core::undo::Undo;
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::state::{AppState, OrMessage, Res};

/// Kinds of file opened in their usual app: documents and pictures. Anything else (a script, a
/// program) is only shown in the file manager, because opening it could run it.
const OPENABLE: &[&str] = &[
    "md", "markdown", "txt", "text", "log", "csv", "tsv", "json", "yaml", "yml", "toml", "xml", "html", "htm", "pdf",
    "rtf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "png", "jpg", "jpeg", "gif", "webp", "heic", "svg",
];

pub fn openable(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| OPENABLE.iter().any(|o| o.eq_ignore_ascii_case(e)))
}

/// Whether Almanac wrote the file: it's among its own notes and artifacts, or a chat changed it.
fn almanac_wrote(ws: &Workspace, path: &Path) -> bool {
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    let Some(file) = real(path) else { return false };
    if [ws.notes_dir(), ws.artifacts_dir()].iter().filter_map(|d| real(d)).any(|d| file.starts_with(d)) {
        return true;
    }
    Undo::new(&ws.state_dir()).all().unwrap_or_default().iter().any(|c| real(&c.path).is_some_and(|p| p == file))
}

/// Opens a file the assistant wrote, in the app the computer uses for it.
#[tauri::command]
pub async fn file_open(app: AppHandle, state: State<'_, AppState>, path: PathBuf) -> Res<()> {
    let ws = state.ws()?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !path.is_file() {
        return Err(format!("{name} isn't there any more."));
    }
    if !openable(&path) {
        return Err(format!(
            "Almanac doesn't open {name} itself, in case it's a program: show it in its folder instead."
        ));
    }
    if !almanac_wrote(&ws, &path) {
        return Err(format!("Almanac opens only files it wrote, and {name} isn't one."));
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).msg()
}

/// Chats saved before tool steps kept the file they wrote: find it in the undo history.
pub fn fill_files(ws: &Workspace, items: &mut [Item]) {
    if !items.iter().any(|i| matches!(i, Item::Tool { change: Some(_), file: None, .. })) {
        return;
    }
    let changes = Undo::new(&ws.state_dir()).all().unwrap_or_default();
    for item in items {
        if let Item::Tool { change: Some(id), file, .. } = item
            && file.is_none()
        {
            *file = changes.iter().find(|c| c.id == *id).map(|c| c.path.clone());
        }
    }
}

#[derive(Debug, Serialize)]
pub struct FileView {
    pub path: PathBuf,
    pub name: String,
    /// Seconds since 1970.
    pub modified: u64,
    pub bytes: u64,
}

/// Almanac's notes and artifacts, newest first.
pub fn workspace_files(ws: &Workspace) -> Vec<FileView> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<FileView>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.is_dir() {
                if depth < 4 {
                    walk(&e.path(), depth + 1, out);
                }
            } else if meta.is_file() {
                let modified =
                    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                out.push(FileView { path: e.path(), name, modified, bytes: meta.len() });
            }
        }
    }
    let mut out = Vec::new();
    walk(&ws.notes_dir(), 0, &mut out);
    walk(&ws.artifacts_dir(), 0, &mut out);
    out.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name)));
    out.truncate(500);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_documents_and_pictures_but_not_programs() {
        for ok in ["plan.md", "list.TXT", "guide.pdf", "photo.jpeg", "page.html"] {
            assert!(openable(Path::new(ok)), "{ok}");
        }
        for no in ["run.sh", "go.command", "tool.py", "Thing.app", "setup.exe", "noext"] {
            assert!(!openable(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn knows_the_files_almanac_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&dir.path().join("Almanac")).unwrap();
        let note = ws.artifacts_dir().join("list.md");
        std::fs::write(&note, "x").unwrap();
        assert!(almanac_wrote(&ws, &note));
        let elsewhere = dir.path().join("elsewhere.md");
        std::fs::write(&elsewhere, "x").unwrap();
        assert!(!almanac_wrote(&ws, &elsewhere), "not in its folders, and no chat wrote it");
        Undo::new(&ws.state_dir()).record("chat", &elsewhere, None, b"x").unwrap();
        assert!(almanac_wrote(&ws, &elsewhere), "a chat wrote it");
        assert_eq!(workspace_files(&ws).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["list.md"]);
    }
}
