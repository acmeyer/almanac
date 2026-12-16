//! Downloading the recommended models (`models/catalog.json`, built in) from inside the app.
//!
//! A download goes into a folder of its own in the models folder, resumes where a stopped one
//! left off, and is checked against the catalog's SHA-256 before it's used (see
//! `models::catalog`). Any other model file can still be added from disk.

use std::collections::HashSet;

use almanac_core::models::{self, catalog::Catalog};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, State};
use tokio_util::sync::CancellationToken;

use crate::packs::{Downloads, PackEvent, Throttle};
use crate::state::{AppState, OrMessage, Res};

#[derive(Debug, Serialize)]
pub struct CatalogModelView {
    pub id: String,
    pub name: String,
    pub maker: String,
    pub description: String,
    pub license: String,
    pub page: String,
    /// The memory it needs, in GB.
    pub memory: u64,
    pub evals: String,
    /// Its download: the model and its vision projector.
    pub size: u64,
    /// Whether it sees photos: it has a vision projector.
    pub photos: bool,
    /// The vision projector's download, when it's still to get for a model already here.
    pub vision_missing: Option<u64>,
    /// Its name in the models folder, when it's there.
    pub installed: Option<String>,
    /// Whether this computer has the memory it needs.
    pub fits: bool,
    /// Bytes of a stopped download kept from before.
    pub partial: u64,
    pub downloading: bool,
}

#[derive(Debug, Serialize)]
pub struct ModelCatalogView {
    /// This computer's memory in GB, when it can be found.
    pub memory: Option<u64>,
    /// The model suggested for this computer: the best one that fits.
    pub suggested: Option<String>,
    pub models: Vec<CatalogModelView>,
}

fn key(id: &str) -> String {
    format!("model:{id}")
}

#[tauri::command]
pub async fn models_catalog(state: State<'_, AppState>, downloads: State<'_, Downloads>) -> Res<ModelCatalogView> {
    let ws = state.ws()?;
    let busy: HashSet<String> = downloads.0.lock().unwrap().keys().cloned().collect();
    tauri::async_runtime::spawn_blocking(move || {
        let catalog = Catalog::built_in();
        let memory = models::catalog::total_memory();
        let suggested = catalog.recommended(memory).map(|m| m.id.clone());
        let models = catalog
            .models
            .into_iter()
            .map(|m| CatalogModelView {
                installed: m.installed(&ws).map(|f| f.name),
                fits: m.fits(memory),
                partial: m.downloaded(&ws),
                downloading: busy.contains(&key(&m.id)),
                size: m.size(),
                photos: m.vision.is_some(),
                vision_missing: m.vision_missing(&ws).then(|| m.vision.as_ref().map_or(0, |v| v.size)),
                id: m.id,
                name: m.name,
                maker: m.maker,
                description: m.description,
                license: m.license,
                page: m.page,
                memory: m.memory,
                evals: m.evals,
            })
            .collect();
        // Memory is sold in GiB and called GB.
        let memory = memory.map(|b| (b as f64 / (1u64 << 30) as f64).round() as u64);
        ModelCatalogView { memory, suggested, models }
    })
    .await
    .msg()
}

/// Downloads a model from the catalog, with its vision projector (or just the projector, for a
/// model already here). When Almanac had no model it could use, it starts using this one; when
/// it's the model in use, it's loaded again to see images. Returns its name in the models folder.
#[tauri::command]
pub async fn model_download(
    app: AppHandle,
    state: State<'_, AppState>,
    downloads: State<'_, Downloads>,
    id: String,
    on_progress: Channel<PackEvent>,
) -> Res<String> {
    let ws = state.ws()?;
    let entry = Catalog::built_in().find(&id).cloned().ok_or_else(|| format!("There's no model called {id}."))?;
    let had_one = models::resolve(&ws, "").is_ok();
    // The model in use, if it can't see images yet.
    let blind = state.engine.lock().await.as_ref().filter(|e| !e.vision).map(|e| e.model.name.clone());
    let cancel = CancellationToken::new();
    {
        let mut busy = downloads.0.lock().unwrap();
        if busy.contains_key(&key(&id)) {
            return Err(format!("{} is already downloading.", entry.name));
        }
        busy.insert(key(&id), cancel.clone());
    }
    let result = async {
        let mut throttle = Throttle::new(&on_progress);
        let mut progress = |done: u64, total: u64| {
            // The whole file is checked against its SHA-256 once it's all here.
            throttle.send(if done >= total {
                PackEvent::Checking { done, total }
            } else {
                PackEvent::Downloading { done, total }
            })
        };
        tokio::select! {
            r = entry.download(&ws, &mut progress) => r.msg(),
            // What's downloaded so far stays for next time.
            _ = cancel.cancelled() => Err("Cancelled.".into()),
        }
    }
    .await;
    downloads.0.lock().unwrap().remove(&key(&id));
    let got = result?;
    // The download worked either way; if switching can't happen now, the person can click Use.
    let reload = blind.as_deref() == Some(got.name.as_str()) && got.mmproj.is_some();
    if (!had_one || reload)
        && let Err(e) = crate::commands::use_model(&app, &state, &got.name)
    {
        eprintln!("couldn't switch to {}: {e}", got.name);
    }
    Ok(got.name)
}

/// Stops a model's download. What's downloaded so far is kept for next time.
#[tauri::command]
pub async fn model_cancel(downloads: State<'_, Downloads>, id: String) -> Res<()> {
    if let Some(c) = downloads.0.lock().unwrap().get(&key(&id)) {
        c.cancel();
    }
    Ok(())
}
