//! Voice in the app: writing down what's said into the microphone, and reading answers aloud.
//! See `almanac_core::voice` for what can do each.
//!
//! A speech model runs in an engine of its own, started the first time it's needed and stopped
//! after a few minutes unused, so it holds memory only while voice is in use. Apple's speech
//! recognition runs as a helper, once per recording. The computer's own voices are the window's
//! (the Web Speech API), so reading aloud with them never comes here.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use almanac_core::Workspace;
use almanac_core::engine::{Engine, EngineOptions};
use almanac_core::llm::Llm;
use almanac_core::models::catalog::Catalog;
use almanac_core::settings::{SettingsEditor, VoiceSettings};
use almanac_core::voice::{self, Task, apple};
use serde::Serialize;
use tauri::ipc::{Channel, InvokeBody, Request, Response};
use tauri::{AppHandle, Manager, State};
use tokio_util::sync::CancellationToken;

use crate::packs::{Downloads, PackEvent, Throttle};
use crate::state::{AppState, OrMessage, Res};

/// How long a speech model stays loaded unused.
const IDLE: Duration = Duration::from_secs(5 * 60);

struct Running {
    name: String,
    engine: Engine,
    used: Instant,
}

#[derive(Default)]
pub struct Voice {
    listen: tokio::sync::Mutex<Option<Running>>,
    speak: tokio::sync::Mutex<Option<Running>>,
    /// Apple's speech recognition as last checked, for the language it was checked for.
    apple: Mutex<Option<(String, apple::Status)>>,
}

impl Voice {
    fn slot(&self, task: Task) -> &tokio::sync::Mutex<Option<Running>> {
        match task {
            Task::Listen => &self.listen,
            Task::Speak => &self.speak,
        }
    }

    /// The engine running `name` for `task`, started (or switched to it) if need be.
    async fn engine(&self, ws: &Workspace, task: Task, name: &str) -> Res<Llm> {
        let mut slot = self.slot(task).lock().await;
        if let Some(r) = slot.as_mut()
            && r.name == name
        {
            r.used = Instant::now();
            return Ok(r.engine.llm.clone());
        }
        if let Some(old) = slot.take() {
            old.engine.stop().await;
        }
        let file = voice::find(ws, name, task).ok_or_else(|| format!("There's no speech model called {name}."))?;
        let log = match task {
            Task::Listen => "listen.log",
            Task::Speak => "speak.log",
        };
        let binary = almanac_core::engine::find_binary().msg()?;
        let engine = Engine::start_with(binary, EngineOptions::for_speech(ws, file.model, log)).await.msg()?;
        let llm = engine.llm.clone();
        *slot = Some(Running { name: name.to_owned(), engine, used: Instant::now() });
        Ok(llm)
    }

    /// Stops the speech models nobody has used for a while.
    async fn stop_idle(&self) {
        for task in [Task::Listen, Task::Speak] {
            let mut slot = self.slot(task).lock().await;
            if slot.as_ref().is_some_and(|r| r.used.elapsed() > IDLE)
                && let Some(r) = slot.take()
            {
                r.engine.stop().await;
            }
        }
    }

    /// Stops a speech model's engine if it's running `name` (or any, for None).
    async fn stop(&self, name: Option<&str>) {
        for task in [Task::Listen, Task::Speak] {
            let mut slot = self.slot(task).lock().await;
            if slot.as_ref().is_some_and(|r| name.is_none_or(|n| r.name.eq_ignore_ascii_case(n)))
                && let Some(r) = slot.take()
            {
                r.engine.stop().await;
            }
        }
    }

    /// Apple's speech recognition, for the language in settings; checked again with `fresh`.
    async fn apple(&self, ws: &Workspace, fresh: bool) -> Option<apple::Status> {
        apple::helper()?;
        let locale = ws.settings.voice.language.clone();
        if !fresh
            && let Some((l, s)) = self.apple.lock().unwrap().clone()
            && l == locale
        {
            return Some(s);
        }
        let status = apple::status(&locale).await;
        *self.apple.lock().unwrap() = Some((locale, status.clone()));
        Some(status)
    }
}

/// Stops idle speech models every half minute. Call once, at startup.
pub fn spawn_idle_stopper(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            app.state::<Voice>().stop_idle().await;
        }
    });
}

/// What does each: listening or speaking.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Using {
    /// Apple's speech recognition.
    Apple { locale: String },
    /// A speech model, by its name in the voice folder.
    Model { name: String },
    /// The computer's own voices, from the window.
    System,
    /// Nothing can listen yet.
    None,
}

/// The speech models that do `task`: the recommended ones first, in the catalog's order.
fn models_for(ws: &Workspace, task: Task) -> Vec<voice::VoiceFile> {
    let catalog = Catalog::built_in();
    let mut found: Vec<voice::VoiceFile> = voice::list(ws).into_iter().filter(|v| v.task == task).collect();
    let rank = |v: &voice::VoiceFile| {
        catalog.voice(task).position(|c| c.stem().eq_ignore_ascii_case(&v.model.name)).unwrap_or(usize::MAX)
    };
    found.sort_by_key(rank);
    found
}

fn listener(ws: &Workspace, apple: Option<&apple::Status>) -> Using {
    let apple_ready =
        apple.filter(|s| s.ready()).map(|s| Using::Apple { locale: s.locale.clone().unwrap_or_default() });
    let first = || models_for(ws, Task::Listen).into_iter().next().map(|v| Using::Model { name: v.model.name });
    match ws.settings.voice.listen.trim() {
        "apple" => apple_ready.unwrap_or(Using::None),
        "" => apple_ready.or_else(first).unwrap_or(Using::None),
        name => voice::find(ws, name, Task::Listen).map_or(Using::None, |v| Using::Model { name: v.model.name }),
    }
}

fn speaker(ws: &Workspace) -> Using {
    let first = || models_for(ws, Task::Speak).into_iter().next().map(|v| Using::Model { name: v.model.name });
    match ws.settings.voice.speak.trim() {
        "system" => Using::System,
        "" => first().unwrap_or(Using::System),
        name => voice::find(ws, name, Task::Speak).map_or(Using::System, |v| Using::Model { name: v.model.name }),
    }
}

#[derive(Debug, Serialize)]
pub struct VoiceModelView {
    pub name: String,
    pub task: Task,
    pub bytes: u64,
    pub path: PathBuf,
}

#[derive(Debug, Serialize)]
pub struct VoiceCatalogView {
    pub id: String,
    pub name: String,
    pub maker: String,
    pub task: Task,
    pub description: String,
    pub languages: String,
    pub license: String,
    pub page: String,
    pub evals: String,
    /// Its download: the model and its projector.
    pub size: u64,
    /// Its name in the voice folder, when it's there.
    pub installed: Option<String>,
    /// Bytes of a stopped download kept from before.
    pub partial: u64,
    pub downloading: bool,
}

#[derive(Debug, Serialize)]
pub struct VoiceInfo {
    pub listen: Using,
    pub speak: Using,
    /// Apple's speech recognition; None where it isn't part of Almanac (anywhere but a Mac).
    pub apple: Option<apple::Status>,
    pub settings: VoiceSettings,
    /// The speech models in the voice folder.
    pub models: Vec<VoiceModelView>,
    /// The recommended ones, best first for each task.
    pub catalog: Vec<VoiceCatalogView>,
    pub folder: PathBuf,
}

fn key(id: &str) -> String {
    format!("voice:{id}")
}

async fn info(state: &AppState, voice: &Voice, downloads: &Downloads, fresh: bool) -> Res<VoiceInfo> {
    let ws = state.ws()?;
    let apple = voice.apple(&ws, fresh).await;
    let busy: std::collections::HashSet<String> = downloads.0.lock().unwrap().keys().cloned().collect();
    tauri::async_runtime::spawn_blocking(move || {
        let catalog = Catalog::built_in()
            .voice
            .into_iter()
            .map(|v| VoiceCatalogView {
                installed: v.installed(&ws).map(|f| f.model.name),
                partial: v.downloaded(&ws),
                downloading: busy.contains(&key(&v.id)),
                size: v.size(),
                id: v.id,
                name: v.name,
                maker: v.maker,
                task: v.task,
                description: v.description,
                languages: v.languages,
                license: v.license,
                page: v.page,
                evals: v.evals,
            })
            .collect();
        let models = voice::list(&ws)
            .into_iter()
            .map(|v| VoiceModelView { name: v.model.name, task: v.task, bytes: v.model.bytes, path: v.model.path })
            .collect();
        VoiceInfo {
            listen: listener(&ws, apple.as_ref()),
            speak: speaker(&ws),
            apple,
            settings: ws.settings.voice.clone(),
            models,
            catalog,
            folder: ws.voice_dir(),
        }
    })
    .await
    .msg()
}

#[tauri::command]
pub async fn voice_info(
    state: State<'_, AppState>,
    voice: State<'_, Voice>,
    downloads: State<'_, Downloads>,
    fresh: Option<bool>,
) -> Res<VoiceInfo> {
    info(&state, &voice, &downloads, fresh.unwrap_or(false)).await
}

/// Gets ready to listen while someone is still speaking: loads the speech model that will write
/// it down. Returns once it's loaded (or failed to load).
#[tauri::command]
pub async fn voice_prepare(state: State<'_, AppState>, voice: State<'_, Voice>) -> Res<()> {
    let ws = state.ws()?;
    let apple = voice.apple(&ws, false).await;
    if let Using::Model { name } = listener(&ws, apple.as_ref()) {
        voice.engine(&ws, Task::Listen, &name).await?;
    }
    Ok(())
}

/// The words in a recording (a WAV file, sent as the request's body).
#[tauri::command]
pub async fn voice_transcribe(
    state: State<'_, AppState>,
    voice: State<'_, Voice>,
    request: Request<'_>,
) -> Res<String> {
    let ws = state.ws()?;
    let InvokeBody::Raw(audio) = request.body() else { return Err("No recording came with it.".into()) };
    let audio = audio.clone();
    let apple = voice.apple(&ws, false).await;
    match listener(&ws, apple.as_ref()) {
        Using::Apple { .. } => {
            let dir = ws.state_dir().join("tmp");
            std::fs::create_dir_all(&dir).msg()?;
            let path = dir.join(format!("speech-{}-{}.wav", std::process::id(), state.next_id()));
            std::fs::write(&path, &audio).msg()?;
            let result = apple::transcribe(&[path.as_path()], &ws.settings.voice.language).await;
            let _ = std::fs::remove_file(&path);
            result.msg()?.pop().unwrap_or_else(|| Ok(String::new())).msg()
        }
        Using::Model { name } => {
            let llm = voice.engine(&ws, Task::Listen, &name).await?;
            llm.transcribe(&audio, "speech.wav", &ws.settings.voice.language).await.msg()
        }
        _ => Err("Nothing can write down speech yet: choose how in Settings, under Voice.".into()),
    }
}

/// `text` read aloud by the speech model that speaks, as a WAV file.
#[tauri::command]
pub async fn voice_speak(state: State<'_, AppState>, voice: State<'_, Voice>, text: String) -> Res<Response> {
    let ws = state.ws()?;
    let Using::Model { name } = speaker(&ws) else {
        return Err("Answers are read by the computer's own voices.".into());
    };
    let llm = voice.engine(&ws, Task::Speak, &name).await?;
    let s = &ws.settings.voice;
    let wav = llm.speak(&text, &s.voice, if s.speed > 0.0 { s.speed } else { 1.0 }).await.msg()?;
    Ok(Response::new(wav))
}

/// The voices of the speech model that speaks (loading it if need be): for a model of Kokoro's
/// kind, only those it can read English with, since it reads only English text.
#[tauri::command]
pub async fn voice_voices(state: State<'_, AppState>, voice: State<'_, Voice>) -> Res<Vec<String>> {
    let ws = state.ws()?;
    let Using::Model { name } = speaker(&ws) else { return Ok(Vec::new()) };
    let llm = voice.engine(&ws, Task::Speak, &name).await?;
    #[derive(serde::Deserialize, Default)]
    struct Props {
        #[serde(default)]
        voices: Vec<String>,
    }
    let props: Props = llm.get_json("/props").await.unwrap_or_default();
    Ok(english_voices(props.voices))
}

/// Kokoro names its voices by language and kind (`af_heart`: American English, female). It reads
/// only English text, so only its English voices are any use.
fn english_voices(voices: Vec<String>) -> Vec<String> {
    let kokoro = |v: &String| {
        let b = v.as_bytes();
        b.len() > 3 && b[2] == b'_' && matches!(b[1], b'f' | b'm')
    };
    if !voices.is_empty() && voices.iter().all(kokoro) {
        voices.into_iter().filter(|v| v.starts_with('a') || v.starts_with('b')).collect()
    } else {
        voices
    }
}

/// Changes a voice setting: `listen`, `speak`, `voice` or `language` (text), `speed` (a number)
/// or `read_aloud` (true or false).
#[tauri::command]
pub async fn voice_set(
    state: State<'_, AppState>,
    voice: State<'_, Voice>,
    downloads: State<'_, Downloads>,
    key: String,
    value: serde_json::Value,
) -> Res<VoiceInfo> {
    let ws = state.ws()?;
    let mut ed = SettingsEditor::open(&ws.settings_path()).msg()?;
    match (key.as_str(), &value) {
        ("listen" | "speak" | "voice" | "language", serde_json::Value::String(s)) => {
            ed.set_str(Some("voice"), &key, s.trim())
        }
        ("speed", serde_json::Value::Number(n)) => {
            let speed = n.as_f64().unwrap_or(1.0).clamp(0.5, 2.0);
            ed.set(Some("voice"), "speed", (speed * 100.0).round() / 100.0);
        }
        ("read_aloud", serde_json::Value::Bool(b)) => ed.set(Some("voice"), "read_aloud", *b),
        _ => return Err(format!("Can't set {key} to {value}.")),
    }
    // A different voice model reads with its own voices.
    if key == "speak" {
        ed.set_str(Some("voice"), "voice", "");
    }
    ed.save().msg()?;
    let fresh = key == "language";
    state.reload()?;
    info(&state, &voice, &downloads, fresh).await
}

/// Asks macOS to get its speech model for the language, from Apple. `on_progress` gets the
/// fraction done.
#[tauri::command]
pub async fn voice_apple_install(
    state: State<'_, AppState>,
    voice: State<'_, Voice>,
    downloads: State<'_, Downloads>,
    on_progress: Channel<f64>,
) -> Res<VoiceInfo> {
    let ws = state.ws()?;
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut progress = |p: f64| {
        if last.elapsed() > Duration::from_millis(150) {
            last = Instant::now();
            let _ = on_progress.send(p);
        }
    };
    let result = apple::install(&ws.settings.voice.language, &mut progress).await;
    let view = info(&state, &voice, &downloads, true).await?;
    result.msg()?;
    Ok(view)
}

/// Downloads a recommended speech model. Returns its name in the voice folder.
#[tauri::command]
pub async fn voice_download(
    state: State<'_, AppState>,
    downloads: State<'_, Downloads>,
    id: String,
    on_progress: Channel<PackEvent>,
) -> Res<String> {
    let ws = state.ws()?;
    let entry =
        Catalog::built_in().find_voice(&id).cloned().ok_or_else(|| format!("There's no speech model called {id}."))?;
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
            throttle.send(if done >= total {
                PackEvent::Checking { done, total }
            } else {
                PackEvent::Downloading { done, total }
            })
        };
        tokio::select! {
            r = entry.download(&ws, &mut progress) => r.msg(),
            _ = cancel.cancelled() => Err("Cancelled.".into()),
        }
    }
    .await;
    downloads.0.lock().unwrap().remove(&key(&id));
    Ok(result?.model.name)
}

#[tauri::command]
pub async fn voice_cancel(downloads: State<'_, Downloads>, id: String) -> Res<()> {
    if let Some(c) = downloads.0.lock().unwrap().get(&key(&id)) {
        c.cancel();
    }
    Ok(())
}

/// Adds a speech model of the person's own: the model file and its projector.
#[tauri::command]
pub async fn voice_add(
    state: State<'_, AppState>,
    voice: State<'_, Voice>,
    downloads: State<'_, Downloads>,
    paths: Vec<PathBuf>,
) -> Res<VoiceInfo> {
    let ws = state.ws()?;
    tauri::async_runtime::spawn_blocking(move || voice::add(&ws, &paths)).await.msg()?.msg()?;
    info(&state, &voice, &downloads, false).await
}

/// Removes a speech model from the voice folder.
#[tauri::command]
pub async fn voice_remove(
    state: State<'_, AppState>,
    voice: State<'_, Voice>,
    downloads: State<'_, Downloads>,
    name: String,
) -> Res<VoiceInfo> {
    let ws = state.ws()?;
    voice.stop(Some(&name)).await;
    tauri::async_runtime::spawn_blocking(move || voice::remove(&ws, &name)).await.msg()?.msg()?;
    info(&state, &voice, &downloads, false).await
}

/// Stops the speech models' engines, freeing their memory.
#[tauri::command]
pub async fn voice_stop(voice: State<'_, Voice>) -> Res<()> {
    voice.stop(None).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_kokoros_english_voices() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(english_voices(v(&["af_heart", "bm_george", "jf_alpha", "zm_yunxi"])), ["af_heart", "bm_george"]);
        assert_eq!(english_voices(v(&["female", "male"])), ["female", "male"]);
    }

    #[test]
    fn chooses_apple_then_a_model_then_nothing() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let ready = apple::Status {
            available: true,
            locale: Some("en-US".into()),
            status: Some("installed".into()),
            reason: None,
        };
        let not_yet = apple::Status { status: Some("supported".into()), ..ready.clone() };
        assert_eq!(listener(&ws, Some(&ready)), Using::Apple { locale: "en-US".into() });
        assert_eq!(listener(&ws, Some(&not_yet)), Using::None);
        assert_eq!(listener(&ws, None), Using::None);
        assert_eq!(speaker(&ws), Using::System);
    }
}
