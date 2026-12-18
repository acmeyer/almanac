//! Almanac's desktop app: a Tauri window over almanac-core.
//!
//! The window (in `app/src`) calls the commands defined here. A chat's progress streams back
//! over a channel as [`chat::UiEvent`]s; the engine's state is broadcast as `engine` events.

mod attachments;
mod chat;
mod command_line;
mod commands;
mod engine;
mod files;
mod model_catalog;
mod notify;
mod packs;
mod sources;
mod state;
mod update;
mod voice;

use tauri::webview::{PermissionKind, PermissionResponse};
use tauri::{Manager, RunEvent};

pub fn run() {
    let root = almanac_core::Workspace::default_root();
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build());
    // Macs post notifications through Apple's notification center (notify.rs) instead.
    #[cfg(any(windows, target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_notification::init());
    #[cfg(target_os = "macos")]
    let builder = builder.on_page_load(raise_when_loaded);
    let app = builder
        .manage(state::AppState::new(root))
        .manage(update::Pending::default())
        .manage(packs::Downloads::default())
        .manage(voice::Voice::default())
        // The microphone button records in the main window. The system still asks the person
        // the first time; the windows that show documents never get the microphone.
        .on_permission_request(|webview, kind| match kind {
            PermissionKind::Microphone if webview.label() == "main" => PermissionResponse::Allow,
            _ => PermissionResponse::Default,
        })
        .setup(|app| {
            fit_window(app);
            sources::close_with_main(app);
            // Linux and Windows bundles keep the PDF library with the app's resources.
            if let Ok(dir) = app.path().resource_dir() {
                almanac_core::bundle::set_resource_dir(dir);
            }
            // Killed or interrupted (Ctrl-C in a terminal), stop the engine before exiting.
            tauri::async_runtime::spawn(async { almanac_core::engine::stop_engines_on_exit_signals(true) });
            voice::spawn_idle_stopper(app.handle());
            notify::setup(app.handle());
            if let Ok(ws) = app.state::<state::AppState>().ws() {
                commands::apply_theme(app.handle(), ws.settings.app.theme);
                engine::spawn_restart(app.handle(), String::new());
                // Attachments added to a message that was never sent.
                std::thread::spawn(move || {
                    almanac_core::attachments::clean_staged(&ws, std::time::Duration::from_secs(24 * 3600))
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            chat::chat_context,
            chat::chat_condense,
            sources::source_document,
            sources::source_window,
            sources::source_open,
            attachments::attachment_stage,
            attachments::attachment_stage_file,
            attachments::attachment_unstage,
            attachments::attachment_read_photo,
            attachments::attachment_bytes,
            attachments::attachment_open,
            command_line::command_line,
            command_line::command_line_install,
            commands::reload,
            commands::models_list,
            commands::model_add,
            commands::model_use,
            commands::engine_restart,
            commands::settings_get,
            commands::settings_set,
            commands::grants_list,
            commands::grant_set,
            commands::grant_remove,
            commands::memory_get,
            commands::memory_set,
            commands::undo_change,
            commands::libraries_list,
            commands::library_create,
            commands::library_add_folder,
            commands::library_import,
            commands::library_sync,
            commands::library_remove,
            commands::reveal,
            files::file_open,
            notify::notify,
            notify::notify_badge,
            packs::packs_catalog,
            packs::pack_download,
            packs::pack_cancel,
            model_catalog::models_catalog,
            model_catalog::model_download,
            model_catalog::model_cancel,
            voice::voice_info,
            voice::voice_prepare,
            voice::voice_transcribe,
            voice::voice_speak,
            voice::voice_voices,
            voice::voice_set,
            voice::voice_apple_install,
            voice::voice_download,
            voice::voice_cancel,
            voice::voice_add,
            voice::voice_remove,
            voice::voice_stop,
            packs::pack_install_file,
            update::update_check,
            update::update_install,
            update::app_restart,
            #[cfg(any(debug_assertions, selftest_update))]
            commands::selftest_report,
            chat::chats_list,
            chat::chat_create,
            chat::chat_validate_workdir,
            chat::chat_open,
            chat::chat_delete,
            chat::chat_rename,
            chat::chat_export_name,
            chat::chat_export,
            chat::chats_export_all,
            chat::chat_set_mode,
            chat::chat_set_workdir,
            chat::send_message,
            chat::stop_turn,
            chat::answer_approval,
        ])
        .build(tauri::generate_context!())
        .expect("error while starting Almanac");
    let mut restarting = false;
    app.run(move |app, event| match event {
        RunEvent::ExitRequested { code, .. } => restarting = code == Some(tauri::RESTART_EXIT_CODE),
        RunEvent::Exit => {
            almanac_core::engine::stop_all_now();
            if restarting && cfg!(target_os = "macos") {
                update::reopen_in_front(app);
            }
        }
        _ => {}
    });
}

/// Shows the window at a size that suits the screen, centered: most of the screen, from 1120 by
/// 780 up to 1440 by 1000, or all of a smaller screen. The window starts hidden so it doesn't jump.
fn fit_window(app: &tauri::App) {
    let Some(window) = app.get_webview_window("main") else { return };
    let monitor = window.current_monitor().ok().flatten().or_else(|| window.primary_monitor().ok().flatten());
    if let Some(m) = monitor {
        let area = m.work_area().size.to_logical::<f64>(m.scale_factor());
        let width = (area.width * 0.7).clamp(1120.0, 1440.0).min(area.width);
        let height = (area.height * 0.85).clamp(780.0, 1000.0).min(area.height);
        let _ = window.set_size(tauri::LogicalSize::new(width, height));
        let _ = window.center();
    }
    let _ = window.show();
}

/// Puts the main window above other apps' windows once its page has loaded, for when macOS won't let
/// this app come forward: up to 0.1.3, updating opened the new version in the background, where its
/// window went unseen. macOS ignores this while the app is still starting.
#[cfg(target_os = "macos")]
fn raise_when_loaded(webview: &tauri::Webview, page: &tauri::webview::PageLoadPayload<'_>) {
    use objc2::{msg_send, runtime::AnyObject};
    if webview.label() != "main" || page.event() != tauri::webview::PageLoadEvent::Finished {
        return;
    }
    let window = webview.window();
    let _ = webview.run_on_main_thread(move || {
        let Ok(ns_window) = window.ns_window() else { return };
        // SAFETY: it's the NSWindow of `window`, which keeps it, used on the main thread.
        unsafe {
            let ns_window: &AnyObject = &*ns_window.cast();
            let _: () = msg_send![ns_window, orderFrontRegardless];
        }
    });
}
