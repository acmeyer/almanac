//! The recommended speech models: `voice` in `models/catalog.json`, built in.
//!
//! Like the chat models, each is pinned to a commit of its Hugging Face repository, with each
//! file's size and SHA-256. A speech model always comes with its projector, the part that hears or
//! speaks, and both download into a folder of their own in the voice folder.

use std::path::PathBuf;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use super::{Task, VoiceFile};
use crate::models::catalog::{Catalog, ModelDownload};
use crate::workspace::Workspace;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VoiceModel {
    /// Picks it, such as `qwen3-asr-0.6b`.
    pub id: String,
    pub name: String,
    /// Who made it.
    pub maker: String,
    pub task: Task,
    pub description: String,
    /// The languages it hears or speaks, in a few words.
    pub languages: String,
    pub license: String,
    /// Its page on Hugging Face.
    pub page: String,
    /// How it did in Almanac's speech evals, in a few words.
    #[serde(default)]
    pub evals: String,
    pub file: ModelDownload,
    pub projector: ModelDownload,
}

impl Catalog {
    /// The recommended speech models that do `task`, best first.
    pub fn voice(&self, task: Task) -> impl Iterator<Item = &VoiceModel> {
        self.voice.iter().filter(move |v| v.task == task)
    }

    pub fn find_voice(&self, id: &str) -> Option<&VoiceModel> {
        self.voice.iter().find(|v| v.id.eq_ignore_ascii_case(id) || v.name.eq_ignore_ascii_case(id))
    }
}

impl VoiceModel {
    /// Its name in the voice folder: the file name without `.gguf`.
    pub fn stem(&self) -> &str {
        self.file.name.strip_suffix(".gguf").unwrap_or(&self.file.name)
    }

    /// The copy in the voice folder, if there is one.
    pub fn installed(&self, ws: &Workspace) -> Option<VoiceFile> {
        super::find(ws, self.stem(), self.task)
    }

    fn dir(&self, ws: &Workspace) -> PathBuf {
        ws.voice_dir().join(&self.id)
    }

    fn missing(&self, ws: &Workspace) -> Vec<(&ModelDownload, PathBuf)> {
        let dir = self.dir(ws);
        [&self.file, &self.projector]
            .into_iter()
            .map(|f| (f, dir.join(&f.name)))
            .filter(|(_, dest)| !dest.exists())
            .collect()
    }

    /// Bytes its download takes: the model and its projector.
    pub fn size(&self) -> u64 {
        self.file.size + self.projector.size
    }

    /// Bytes downloaded so far by a download that was stopped.
    pub fn downloaded(&self, ws: &Workspace) -> u64 {
        self.missing(ws)
            .iter()
            .map(|(_, dest)| {
                let mut part = dest.clone().into_os_string();
                part.push(".part");
                std::fs::metadata(part).map_or(0, |m| m.len())
            })
            .sum()
    }

    /// Downloads what isn't there yet, picking up a stopped download where it left off and
    /// checking each file against its SHA-256. `progress` gets the bytes downloaded and the total.
    pub async fn download(&self, ws: &Workspace, progress: &mut (dyn FnMut(u64, u64) + Send)) -> Result<VoiceFile> {
        let missing = self.missing(ws);
        let total: u64 = missing.iter().map(|(f, _)| f.size).sum();
        let need = total.saturating_sub(self.downloaded(ws));
        std::fs::create_dir_all(ws.voice_dir())?;
        if let Some(free) = crate::fsutil::free_space(&ws.voice_dir())
            && free < need + (1 << 30)
        {
            bail!(
                "{} needs {:.1} GB free, and the disk with Almanac's folder has {:.1} GB.",
                self.name,
                need as f64 / 1e9,
                free as f64 / 1e9
            );
        }
        let mut before = 0;
        for (file, path) in missing {
            let mut each = |done: u64, _: Option<u64>| progress(before + done, total);
            if let Err(e) = crate::pack::fetch::fetch(&file.url, &path, &file.sha256, &mut each).await {
                // Keeps what's downloaded for next time; removes the folder only if there's none.
                let _ = std::fs::remove_dir(self.dir(ws));
                return Err(e);
            }
            before += file.size;
        }
        match self.installed(ws) {
            Some(v) => Ok(v),
            None => bail!(
                "{} downloaded, but its projector doesn't say it can {}.",
                self.name,
                match self.task {
                    Task::Listen => "hear",
                    Task::Speak => "speak",
                }
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_catalog_pins_each_speech_model() {
        let c = Catalog::built_in();
        assert!(c.voice(Task::Listen).next().is_some(), "no speech model that listens");
        assert!(c.voice(Task::Speak).next().is_some(), "no speech model that speaks");
        let mut ids = std::collections::HashSet::new();
        for v in &c.voice {
            assert!(ids.insert(&v.id), "{} is listed twice", v.id);
            assert!(c.find(&v.id).is_none(), "{} is also a chat model's id", v.id);
            for f in [&v.file, &v.projector] {
                assert!(f.name.ends_with(".gguf") && f.size > 0, "{}", v.id);
                assert!(f.sha256.len() == 64 && f.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", v.id);
                let (_, rest) = f.url.split_once("/resolve/").expect("a Hugging Face file address");
                let (commit, file) = rest.split_once('/').unwrap();
                assert!(commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()), "{}", v.id);
                assert_eq!(file, f.name);
            }
            assert!(v.projector.name.starts_with("mmproj"), "{}", v.id);
            assert_eq!(v.projector.url, v.file.url.replace(&v.file.name, &v.projector.name), "{}", v.id);
        }
    }

    #[test]
    fn a_downloaded_speech_model_is_found_by_its_file() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let v = VoiceModel {
            id: "tiny-tts".into(),
            name: "Tiny TTS".into(),
            maker: String::new(),
            task: Task::Speak,
            description: String::new(),
            languages: String::new(),
            license: String::new(),
            page: String::new(),
            evals: String::new(),
            file: ModelDownload { name: "tiny.gguf".into(), url: String::new(), size: 4, sha256: String::new() },
            projector: ModelDownload {
                name: "mmproj-tiny.gguf".into(),
                url: String::new(),
                size: 9,
                sha256: String::new(),
            },
        };
        assert_eq!(v.size(), 13);
        assert!(v.installed(&ws).is_none());
        let dir = ws.voice_dir().join("tiny-tts");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tiny.gguf"), b"GGUF").unwrap();
        std::fs::write(dir.join("mmproj-tiny.gguf.part"), b"GGUF").unwrap();
        assert_eq!(v.downloaded(&ws), 4);
        super::super::tests::projector(&dir.join("mmproj-tiny.gguf"), false, true);
        assert_eq!(v.installed(&ws).unwrap().model.name, "tiny");
    }
}
