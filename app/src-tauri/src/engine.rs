//! Starting and switching the engine. Its state goes to the window as `engine` events.

use almanac_core::engine::{Engine, EngineOptions};
use almanac_core::models;
use tauri::{AppHandle, Emitter, Manager};
use tokio_util::sync::CancellationToken;

use crate::state::{AppState, EngineState, EngineStatus};

fn publish(app: &AppHandle, status: EngineStatus) {
    let state = app.state::<AppState>();
    *state.status.lock().unwrap() = status.clone();
    let _ = app.emit("engine", status);
}

/// Stops the engine, if one is running, and starts one with `choice` (a model name or path;
/// empty for the one in settings). Returns when it's ready, failed or was superseded.
pub async fn restart(app: AppHandle, choice: String) {
    let state = app.state::<AppState>();
    let generation = state.engine_generation.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let current = || state.engine_generation.load(std::sync::atomic::Ordering::SeqCst) == generation;
    // A model still loading for an earlier request is abandoned now, not when it's ready.
    if let Some(token) = state.loading.lock().unwrap().take() {
        token.cancel();
    }
    let _starting = state.engine_start.lock().await;
    if !current() {
        return;
    }
    // Free the old model's memory before loading the next.
    if let Some(old) = state.engine.lock().await.take() {
        old.stop().await;
    }
    let ws = match state.ws() {
        Ok(ws) => ws,
        Err(e) => {
            publish(&app, EngineStatus { state: EngineState::Error, error: Some(e), ..Default::default() });
            return;
        }
    };
    if models::list(&ws).is_empty() && choice.is_empty() && ws.settings.model.is_empty() {
        publish(&app, EngineStatus::default());
        return;
    }
    let model = match models::resolve(&ws, &choice) {
        Ok(m) => m,
        Err(e) => {
            publish(
                &app,
                EngineStatus { state: EngineState::Error, error: Some(format!("{e:#}")), ..Default::default() },
            );
            return;
        }
    };
    let opts = EngineOptions::from_workspace(&ws, model.clone());
    let loading = EngineStatus {
        state: EngineState::Loading,
        model: Some(model.name.clone()),
        model_bytes: model.bytes,
        context: opts.context,
        log_path: Some(opts.log_path.clone()),
        ..Default::default()
    };
    publish(&app, loading.clone());
    let token = CancellationToken::new();
    *state.loading.lock().unwrap() = Some(token.clone());
    let started = tokio::select! {
        r = Engine::start(opts) => r,
        // Dropping the start stops the half-loaded engine.
        _ = token.cancelled() => return,
    };
    state.loading.lock().unwrap().take();
    if !current() {
        return;
    }
    match started {
        Ok(engine) => {
            let status = EngineStatus {
                state: EngineState::Ready,
                context: engine.context,
                tools: engine.supports_tools(),
                vision: engine.vision,
                vision_failed: engine.vision_failed,
                ..loading
            };
            *state.engine.lock().await = Some(engine);
            publish(&app, status);
        }
        Err(e) => {
            publish(&app, EngineStatus { state: EngineState::Error, error: Some(format!("{e:#}")), ..loading });
        }
    }
}

/// Starts a restart in the background.
pub fn spawn_restart(app: &AppHandle, choice: String) {
    let app = app.clone();
    tauri::async_runtime::spawn(restart(app, choice));
}
