// Attaching files and photos to a message: they're staged as they're added (see
// almanac_core::attachments), and kept with the chat once the message is sent. Photos come in as
// JPEGs the window has made from whatever it was given.

use std::path::PathBuf;

use almanac_core::attachments::{self, Staged};
use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

use crate::state::{AppState, OrMessage, Res};

/// Photo types the window makes JPEGs of before they're staged.
const PHOTOS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "bmp", "tif", "tiff", "avif"];

/// Stages a file's bytes, sent as the request's body, under the name in its `x-name` header
/// (URI-encoded): a photo the window made smaller, or one pasted in.
#[tauri::command]
pub async fn attachment_stage(state: State<'_, AppState>, request: Request<'_>) -> Res<Staged> {
    let ws = state.ws()?;
    let name = request.headers().get("x-name").and_then(|v| v.to_str().ok()).map(decode).unwrap_or_default();
    let InvokeBody::Raw(bytes) = request.body() else { return Err("No file came with it.".into()) };
    let bytes = bytes.clone();
    tauri::async_runtime::spawn_blocking(move || attachments::stage(&ws, &name, &bytes)).await.msg()?.msg()
}

/// Stages a file on disk: one chosen or dropped that isn't a photo.
#[tauri::command]
pub async fn attachment_stage_file(state: State<'_, AppState>, path: PathBuf) -> Res<Staged> {
    let ws = state.ws()?;
    tauri::async_runtime::spawn_blocking(move || attachments::stage_file(&ws, &path)).await.msg()?.msg()
}

/// Takes a staged attachment off a message that wasn't sent.
#[tauri::command]
pub async fn attachment_unstage(state: State<'_, AppState>, id: String) -> Res<()> {
    attachments::unstage(&state.ws()?, &id);
    Ok(())
}

/// A photo chosen or dropped, for the window to make a JPEG of: photos only.
#[tauri::command]
pub async fn attachment_read_photo(path: PathBuf) -> Res<Response> {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if !PHOTOS.contains(&ext.as_str()) {
        return Err("That isn't a photo.".into());
    }
    let size = std::fs::metadata(&path).msg()?.len();
    if size > attachments::MAX_BYTES {
        return Err(format!("It's too big to attach (the limit is {} MB).", attachments::MAX_BYTES >> 20));
    }
    Ok(Response::new(tokio::fs::read(&path).await.msg()?))
}

/// One of a chat's attachments, to show it.
#[tauri::command]
pub async fn attachment_bytes(state: State<'_, AppState>, chat: String, name: String) -> Res<Response> {
    let path = attachments::path(&state.ws()?, &chat, &name).msg()?;
    Ok(Response::new(tokio::fs::read(&path).await.msg()?))
}

/// Opens one of a chat's attachments in the app for its type.
#[tauri::command]
pub async fn attachment_open(app: AppHandle, state: State<'_, AppState>, chat: String, name: String) -> Res<()> {
    let path = attachments::path(&state.ws()?, &chat, &name).msg()?;
    if !path.is_file() {
        return Err(format!("{name} isn't there any more."));
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).msg()
}

/// Percent-decoding, for the name header.
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(hex) = std::str::from_utf8(&b[i + 1..i + 3])
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn decodes_names() {
        assert_eq!(super::decode("Screen%20Shot%202026-12-16%20at%209.41.png"), "Screen Shot 2026-12-16 at 9.41.png");
        assert_eq!(super::decode("caf%C3%A9.jpg"), "café.jpg");
        assert_eq!(super::decode("100%"), "100%");
        assert_eq!(super::decode("a%2"), "a%2");
        assert_eq!(super::decode("%é"), "%é");
    }
}
