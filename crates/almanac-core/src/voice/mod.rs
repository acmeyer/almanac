//! Voice: speaking a question, and hearing answers read aloud.
//!
//! - **Listening** (speech to text) uses Apple's own speech recognition on a Mac with macOS 26 or
//!   later ([`apple`]), which runs on the Mac, or a speech model run in an engine of its own.
//! - **Speaking** (text to speech) uses the computer's own voices, from the app's window, or a
//!   speech model.
//!
//! Speech models are GGUF files that come with a projector, the part that hears or speaks. They're
//! kept in `voice/` in Almanac's folder, one folder each, apart from the chat models. The
//! recommended ones are in `models/catalog.json`, under `voice` ([`catalog`]).

pub mod apple;
pub mod catalog;
mod gguf;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::models::ModelFile;
use crate::workspace::Workspace;

/// What a speech model does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Task {
    /// Turns speech into text.
    Listen,
    /// Reads text aloud.
    Speak,
}

/// A speech model in the voice folder.
#[derive(Debug, Clone)]
pub struct VoiceFile {
    pub model: ModelFile,
    pub task: Task,
}

impl Workspace {
    /// Where speech models are kept.
    pub fn voice_dir(&self) -> PathBuf {
        self.root.join("voice")
    }
}

/// What a projector does, from its metadata: hears, speaks, or neither (it sees, say).
pub fn task_of(projector: &Path) -> Option<Task> {
    let flags = gguf::flags(projector, &["clip.has_audio_encoder", "clip.has_gen_audio_encoder"]).ok()?;
    match (flags[0], flags[1]) {
        (_, true) => Some(Task::Speak),
        (true, false) => Some(Task::Listen),
        _ => None,
    }
}

/// Every speech model in the voice folder with a projector that hears or speaks, by name.
pub fn list(ws: &Workspace) -> Vec<VoiceFile> {
    let mut found: Vec<VoiceFile> = ignore::WalkBuilder::new(ws.voice_dir())
        .standard_filters(false)
        .max_depth(Some(3))
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file() || t.is_symlink()))
        .filter(|e| crate::models::is_model(e.path()))
        .filter_map(|e| {
            let model = crate::models::describe(e.path());
            let task = task_of(model.mmproj.as_deref()?)?;
            Some(VoiceFile { model, task })
        })
        .collect();
    found.sort_by_key(|v| v.model.name.to_lowercase());
    found
}

/// The speech model called `name` (its file name without `.gguf`) that does `task`.
pub fn find(ws: &Workspace, name: &str, task: Task) -> Option<VoiceFile> {
    list(ws).into_iter().find(|v| v.task == task && v.model.name.eq_ignore_ascii_case(name))
}

/// Adds a speech model of the person's own: its model file and its projector (in either order),
/// copied into a folder of their own in the voice folder.
pub fn add(ws: &Workspace, files: &[PathBuf]) -> Result<VoiceFile> {
    let is_projector = |p: &Path| {
        p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().starts_with("mmproj"))
            || task_of(p).is_some()
    };
    let (projectors, models): (Vec<&PathBuf>, Vec<&PathBuf>) = files.iter().partition(|p| is_projector(p));
    let ([model], [projector]) = (models.as_slice(), projectors.as_slice()) else {
        bail!(
            "Choose two files: the speech model and its projector (its name starts with mmproj), both .gguf files from the same page."
        );
    };
    for p in [model, projector] {
        if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("gguf")) {
            bail!("{} isn't a .gguf file", p.display());
        }
    }
    let Some(task) = task_of(projector) else {
        bail!(
            "{} doesn't hear or speak: it may be one that lets a model see images.",
            projector.file_name().unwrap_or_default().to_string_lossy()
        );
    };
    let name = model.file_stem().context("no file name")?.to_string_lossy().into_owned();
    let dir = ws.voice_dir().join(&name);
    if dir.exists() {
        bail!("{name} is already in the voice folder");
    }
    std::fs::create_dir_all(&dir)?;
    let copied = (|| -> Result<()> {
        for src in [model, projector] {
            let dest = dir.join(src.file_name().context("no file name")?);
            // A temporary name first, so a stopped copy never looks like a model.
            let partial = dest.with_extension("gguf.partial");
            std::fs::copy(src, &partial).with_context(|| format!("copying {}", src.display()))?;
            std::fs::rename(&partial, &dest)?;
        }
        Ok(())
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    Ok(VoiceFile { model: crate::models::describe(&dir.join(model.file_name().unwrap())), task })
}

/// Removes a speech model from the voice folder: its folder, when it has one of its own.
pub fn remove(ws: &Workspace, name: &str) -> Result<()> {
    let Some(v) = list(ws).into_iter().find(|v| v.model.name.eq_ignore_ascii_case(name)) else {
        bail!("There's no speech model called {name}.");
    };
    let dir = v.model.path.parent().context("no folder")?;
    if dir != ws.voice_dir() && dir.starts_with(ws.voice_dir()) {
        std::fs::remove_dir_all(dir)?;
    } else {
        std::fs::remove_file(&v.model.path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A projector file with the given flags set.
    pub(crate) fn projector(path: &Path, hears: bool, speaks: bool) {
        let mut b = b"GGUF".to_vec();
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes());
        b.extend_from_slice(&2u64.to_le_bytes());
        for (key, on) in [("clip.has_audio_encoder", hears), ("clip.has_gen_audio_encoder", speaks)] {
            b.extend_from_slice(&(key.len() as u64).to_le_bytes());
            b.extend_from_slice(key.as_bytes());
            b.extend_from_slice(&7u32.to_le_bytes());
            b.push(on as u8);
        }
        std::fs::write(path, b).unwrap();
    }

    #[test]
    fn lists_speech_models_by_what_their_projector_does() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        for (name, hears, speaks) in [("asr", true, false), ("tts", false, true), ("vision", false, false)] {
            let dir = ws.voice_dir().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{name}-Q8_0.gguf")), b"GGUF").unwrap();
            projector(&dir.join(format!("mmproj-{name}.gguf")), hears, speaks);
        }
        // A model without its projector can't hear or speak.
        std::fs::create_dir_all(ws.voice_dir().join("bare")).unwrap();
        std::fs::write(ws.voice_dir().join("bare/bare.gguf"), b"GGUF").unwrap();
        let found: Vec<_> = list(&ws).into_iter().map(|v| (v.model.name, v.task)).collect();
        assert_eq!(found, [("asr-Q8_0".to_string(), Task::Listen), ("tts-Q8_0".to_string(), Task::Speak)]);
        assert!(find(&ws, "ASR-q8_0", Task::Listen).is_some());
        assert!(find(&ws, "asr-Q8_0", Task::Speak).is_none());
        // Speech models aren't chat models.
        assert!(crate::models::list(&ws).is_empty());
        remove(&ws, "tts-Q8_0").unwrap();
        assert!(!ws.voice_dir().join("tts").exists());
    }

    #[test]
    fn adds_a_model_with_its_projector() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let src = tempfile::tempdir().unwrap();
        let model = src.path().join("Speaker-F16.gguf");
        std::fs::write(&model, b"GGUF").unwrap();
        let proj = src.path().join("mmproj-Speaker-F16.gguf");
        projector(&proj, false, true);
        assert!(add(&ws, std::slice::from_ref(&model)).is_err(), "a model alone can't speak");
        let v = add(&ws, &[proj.clone(), model.clone()]).unwrap();
        assert_eq!((v.model.name.as_str(), v.task), ("Speaker-F16", Task::Speak));
        assert!(v.model.mmproj.is_some());
        assert!(add(&ws, &[model, proj]).is_err(), "it's there already");
    }
}
