//! Reading a cited source: a window showing the library document an answer cites, at the
//! passage it used, and opening where it came from (a pack document's web page, or one's own
//! file).

use almanac_core::library::{Document, Libraries};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_opener::OpenerExt;

use crate::state::{AppState, OrMessage, Res};

/// Passages shown before and after the cited one: whole articles and chapters, and a long
/// book's text around the passage.
const AROUND: i64 = 150;

async fn document(state: &State<'_, AppState>, id: &str, page: bool) -> Res<Document> {
    let ws = state.ws()?;
    let id = id.to_owned();
    let found = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Option<Document>> {
        let mut doc = Libraries::open(&ws, None)?.document(&id, AROUND)?;
        if page && let Some(d) = doc.as_mut() {
            d.find_page();
        }
        Ok(doc)
    })
    .await
    .msg()?
    .msg()?;
    found.ok_or_else(|| "That source isn't in your libraries any more.".to_owned())
}

/// Closing the main window closes the source window too, so Almanac quits as it did before
/// there was one, rather than staying open with no way back to the chats.
pub fn close_with_main(app: &tauri::App) {
    let Some(main) = app.get_webview_window("main") else { return };
    let handle = app.handle().clone();
    main.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event
            && let Some(source) = handle.get_webview_window("source")
        {
            let _ = source.close();
        }
    });
}

/// The document a passage is in, to show in the source window.
#[tauri::command]
pub async fn source_document(state: State<'_, AppState>, id: String) -> Res<Document> {
    document(&state, &id, true).await
}

/// What the source window shows: a passage, and the passages to mark (`matched`: the ones an
/// answer drew on, else what was read).
#[derive(Clone, Serialize)]
struct Show {
    id: String,
    marks: Vec<String>,
    matched: bool,
}

fn query(value: &str) -> String {
    value.replace('%', "%25").replace('&', "%26").replace('#', "%23").replace('+', "%2B").replace(' ', "%20")
}

/// Shows a passage in the source window, opening the window if it isn't open.
#[tauri::command]
pub async fn source_window(app: AppHandle, id: String, marks: Vec<String>, matched: bool) -> Res<()> {
    if let Some(window) = app.get_webview_window("source") {
        app.emit_to("source", "source", Show { id, marks, matched }).msg()?;
        let _ = window.unminimize();
        return window.set_focus().msg();
    }
    let url = format!(
        "index.html?source={}&marks={}&matched={}",
        query(&id),
        query(&marks.join(",")),
        if matched { "1" } else { "" }
    );
    WebviewWindowBuilder::new(&app, "source", WebviewUrl::App(url.into()))
        .title("Source")
        .inner_size(720.0, 780.0)
        .min_inner_size(480.0, 400.0)
        .center()
        .build()
        .msg()?;
    Ok(())
}

/// Opens where a source came from: one's own file, in the app it opens with, or a pack
/// document's web page.
#[tauri::command]
pub async fn source_open(app: AppHandle, state: State<'_, AppState>, id: String) -> Res<()> {
    let doc = document(&state, &id, false).await?;
    if let Some(file) = doc.file {
        return app.opener().open_path(file.to_string_lossy(), None::<&str>).msg();
    }
    match doc.url.filter(|u| u.starts_with("https://") || u.starts_with("http://")) {
        Some(url) => app.opener().open_url(url, None::<&str>).msg(),
        None => Err("This document is only in the pack: there's no page to open.".to_owned()),
    }
}
