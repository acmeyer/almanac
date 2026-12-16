//! Packs: the catalog of published packs, downloading and installing them, and installing one
//! from a file the person already has.
//!
//! The catalog is the one built into the app (`packs/catalog.json` when it was built). A
//! download fetches each part from its release, resuming after an interruption and checking it
//! against the catalog's SHA-256, then puts the parts together, checks the pack's own checksum
//! and unpacks it into the packs folder (see `pack::release`). Parts are kept in `downloads/`
//! until the pack is installed, so a cancelled or failed download picks up where it stopped.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use almanac_core::pack;
use almanac_core::pack::release::{self, Catalog, CatalogPack};
use serde::Serialize;
use tauri::State;
use tauri::ipc::Channel;
use tokio_util::sync::CancellationToken;

use crate::state::{AppState, OrMessage, Res};

/// Downloads under way, by pack (and `model:<id>` for models), so they can be cancelled.
#[derive(Default)]
pub struct Downloads(pub(crate) Mutex<HashMap<String, CancellationToken>>);

#[derive(Debug, Serialize)]
pub struct CatalogPackView {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub license: String,
    pub noncommercial: bool,
    pub docs: u64,
    /// How much there is to download, and the pack's size once installed.
    pub download: u64,
    pub size: u64,
    pub sources: Vec<String>,
    /// The version installed, if any.
    pub installed: Option<String>,
    /// Bytes of an unfinished download kept from before.
    pub partial: u64,
    pub downloading: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PackEvent {
    Downloading { done: u64, total: u64 },
    Checking { done: u64, total: u64 },
    Unpacking { done: u64, total: u64 },
}

/// Installed packs' versions, by slug.
fn installed(ws: &almanac_core::Workspace) -> HashMap<String, String> {
    pack::files_in(&ws.packs_dir())
        .iter()
        .filter_map(|f| pack::read_manifest(f).ok())
        .map(|m| (m.slug, m.version))
        .collect()
}

#[tauri::command]
pub async fn packs_catalog(state: State<'_, AppState>, downloads: State<'_, Downloads>) -> Res<Vec<CatalogPackView>> {
    let ws = state.ws()?;
    let busy: HashSet<String> = downloads.0.lock().unwrap().keys().cloned().collect();
    tauri::async_runtime::spawn_blocking(move || {
        let have = installed(&ws);
        Catalog::built_in()
            .packs
            .into_iter()
            .map(|p| CatalogPackView {
                partial: release::downloaded(&ws.root, &p),
                downloading: busy.contains(&p.manifest.slug),
                installed: have.get(&p.manifest.slug).cloned(),
                download: p.download_size(),
                size: p.size,
                sources: p.manifest.sources.iter().map(|s| s.name.clone()).collect(),
                slug: p.manifest.slug,
                name: p.manifest.name,
                description: p.manifest.description,
                version: p.manifest.version,
                license: p.manifest.license,
                noncommercial: p.manifest.noncommercial,
                docs: p.manifest.docs,
            })
            .collect()
    })
    .await
    .msg()
}

/// Sends progress a few times a second at most.
pub(crate) struct Throttle<'a> {
    ch: &'a Channel<PackEvent>,
    last: Instant,
}

impl<'a> Throttle<'a> {
    pub(crate) fn new(ch: &'a Channel<PackEvent>) -> Self {
        Throttle { ch, last: Instant::now() - Duration::from_secs(1) }
    }
    pub(crate) fn send(&mut self, e: PackEvent) {
        if self.last.elapsed() > Duration::from_millis(150) {
            self.last = Instant::now();
            let _ = self.ch.send(e);
        }
    }
}

/// Downloads a pack from the catalog and installs it. Returns its name.
#[tauri::command]
pub async fn pack_download(
    state: State<'_, AppState>,
    downloads: State<'_, Downloads>,
    slug: String,
    on_progress: Channel<PackEvent>,
) -> Res<String> {
    let ws = state.ws()?;
    let entry = Catalog::built_in()
        .packs
        .into_iter()
        .find(|p| p.manifest.slug == slug)
        .ok_or_else(|| format!("There's no pack called {slug} in the catalog."))?;
    let cancel = CancellationToken::new();
    {
        let mut busy = downloads.0.lock().unwrap();
        if busy.contains_key(&slug) {
            return Err(format!("{} is already downloading.", entry.manifest.name));
        }
        busy.insert(slug.clone(), cancel.clone());
    }
    let result = download_and_install(&ws, &entry, &cancel, &on_progress).await;
    downloads.0.lock().unwrap().remove(&slug);
    result
}

async fn download_and_install(
    ws: &almanac_core::Workspace,
    entry: &CatalogPack,
    cancel: &CancellationToken,
    on_progress: &Channel<PackEvent>,
) -> Res<String> {
    release::check_space(&ws.root, entry).msg()?;
    let mut throttle = Throttle::new(on_progress);
    let mut progress = |done, total| throttle.send(PackEvent::Downloading { done, total });
    let parts = tokio::select! {
        r = release::download_parts(&ws.root, entry, &mut progress) => r.msg()?,
        // What's downloaded so far stays for next time.
        _ = cancel.cancelled() => return Err("Cancelled.".into()),
    };
    // Each part matched the catalog's checksum as it downloaded; unpacking checks the pack's.
    let (root, packs_dir, entry, ch) = (ws.root.clone(), ws.packs_dir(), entry.clone(), on_progress.clone());
    let m = tauri::async_runtime::spawn_blocking(move || {
        let mut throttle = Throttle::new(&ch);
        release::install_downloaded(&root, &packs_dir, &entry, &parts, &mut |done, total| {
            throttle.send(PackEvent::Unpacking { done, total })
        })
    })
    .await
    .msg()?
    .msg()?;
    Ok(m.name)
}

/// Stops a pack's download. What's downloaded so far is kept for next time.
#[tauri::command]
pub async fn pack_cancel(downloads: State<'_, Downloads>, slug: String) -> Res<()> {
    if let Some(c) = downloads.0.lock().unwrap().get(&slug) {
        c.cancel();
    }
    Ok(())
}

/// Installs a pack from a file the person has: a pack file (`.almanac`), copied into the packs
/// folder, or a published pack (`.almanac.zst`, or any one of its parts), checked against the
/// catalog when it's listed there, put back together and unpacked. Returns its name.
#[tauri::command]
pub async fn pack_install_file(
    state: State<'_, AppState>,
    path: PathBuf,
    on_progress: Channel<PackEvent>,
) -> Res<String> {
    let ws = state.ws()?;
    tauri::async_runtime::spawn_blocking(move || install_file(&ws, &path, &on_progress)).await.msg()?
}

fn install_file(ws: &almanac_core::Workspace, path: &Path, on_progress: &Channel<PackEvent>) -> Res<String> {
    let packs_dir = ws.packs_dir();
    if release::is_compressed(path) {
        let parts = release::parts_of(path);
        if parts.is_empty() {
            return Err(format!("{} isn't there any more.", path.display()));
        }
        let catalog = Catalog::built_in();
        let entry = catalog.entry_for(&parts);
        if let Some(entry) = entry {
            let mut throttle = Throttle::new(on_progress);
            release::check_parts(&parts, entry, &mut |done, total| {
                throttle.send(PackEvent::Checking { done, total });
            })
            .msg()?;
        }
        let mut throttle = Throttle::new(on_progress);
        let (_, m) = release::assemble(&parts, &packs_dir, entry.map(|e| e.sha256.as_str()), &mut |done, total| {
            throttle.send(PackEvent::Unpacking { done, total });
        })
        .msg()?;
        return Ok(m.name);
    }
    let m = pack::read_manifest(path).map_err(|_| format!("{} isn't an Almanac pack.", path.display()))?;
    std::fs::create_dir_all(&packs_dir).msg()?;
    let dest = packs_dir.join(format!("{}.{}", m.slug, pack::EXTENSION));
    let tmp = packs_dir.join(format!(".incoming-{}.almanac.part", std::process::id()));
    std::fs::copy(path, &tmp).msg()?;
    if dest.exists() || dest.is_symlink() {
        std::fs::remove_file(&dest).msg()?;
    }
    std::fs::rename(&tmp, &dest).msg()?;
    Ok(m.name)
}
