//! The recommended models Almanac downloads for you: `models/catalog.json`, built in.
//!
//! Each entry is a GGUF file published on Hugging Face, pinned to a commit of its repository,
//! with its size and SHA-256, and the vision projector that lets the model see images. The catalog lists only models that did well in Almanac's evals;
//! any other model file can still be added with `models::add`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::ModelFile;
use crate::workspace::Workspace;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    pub format: u32,
    /// Best first: the first that fits a computer is the one suggested for it.
    pub models: Vec<CatalogModel>,
    /// Speech models, for speaking questions and hearing answers: see [`crate::voice::catalog`].
    #[serde(default)]
    pub voice: Vec<crate::voice::catalog::VoiceModel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogModel {
    /// Picks it on the command line, such as `qwen3.8-27b`.
    pub id: String,
    pub name: String,
    /// Who made it.
    pub maker: String,
    pub description: String,
    pub license: String,
    /// Its page on Hugging Face.
    pub page: String,
    /// The computer memory it needs to run well, in GB.
    pub memory: u64,
    /// How it did in Almanac's evals, in a few words.
    pub evals: String,
    pub file: ModelDownload,
    /// The vision projector that lets it see images, downloaded with it into its folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<ModelDownload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDownload {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Catalog {
    /// The catalog Almanac was built with.
    pub fn built_in() -> Catalog {
        serde_json::from_str(include_str!("../../../../models/catalog.json")).unwrap_or_default()
    }

    pub fn load(path: &Path) -> Result<Catalog> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))
    }

    /// A model by its id or its name, in any case.
    pub fn find(&self, name: &str) -> Option<&CatalogModel> {
        self.models.iter().find(|m| m.id.eq_ignore_ascii_case(name) || m.name.eq_ignore_ascii_case(name))
    }

    /// The model to suggest for a computer with this much memory (in bytes): the first that fits.
    pub fn recommended(&self, memory: Option<u64>) -> Option<&CatalogModel> {
        self.models.iter().find(|m| m.fits(memory))
    }
}

impl CatalogModel {
    /// Whether it runs well with this much memory. Unknown memory fits anything.
    pub fn fits(&self, memory: Option<u64>) -> bool {
        // A computer sold with 16 GB reports 16 GiB, or a little less on Linux, where the kernel
        // keeps some for itself.
        memory.is_none_or(|bytes| bytes as f64 >= self.memory as f64 * 0.9 * (1u64 << 30) as f64)
    }

    /// Its name in the models folder: the file name without `.gguf`.
    pub fn stem(&self) -> &str {
        self.file.name.strip_suffix(".gguf").unwrap_or(&self.file.name)
    }

    /// The copy in the models folder, if there is one, however it got there.
    pub fn installed(&self, ws: &Workspace) -> Option<ModelFile> {
        super::list(ws).into_iter().find(|m| m.name.eq_ignore_ascii_case(self.stem()))
    }

    /// Where a download goes: a folder of its own in the models folder.
    pub fn dest(&self, ws: &Workspace) -> PathBuf {
        ws.models_dir().join(&self.id).join(&self.file.name)
    }

    /// Its files and where each goes: the model, then its vision projector.
    fn files(&self, ws: &Workspace) -> Vec<(&ModelDownload, PathBuf)> {
        let dest = self.dest(ws);
        let mut files = vec![(&self.file, dest.clone())];
        if let (Some(v), Some(dir)) = (&self.vision, dest.parent()) {
            files.push((v, dir.join(&v.name)));
        }
        files
    }

    /// The files still to download.
    fn missing(&self, ws: &Workspace) -> Vec<(&ModelDownload, PathBuf)> {
        self.files(ws).into_iter().filter(|(_, dest)| !dest.exists()).collect()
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

    /// Bytes its download takes: the model and its vision projector.
    pub fn size(&self) -> u64 {
        self.file.size + self.vision.as_ref().map_or(0, |v| v.size)
    }

    /// It's here without the vision projector that lets it see images: downloaded before the
    /// catalog had one, or added from a file. Downloading it again fetches just that.
    pub fn vision_missing(&self, ws: &Workspace) -> bool {
        self.vision.is_some() && self.installed(ws).is_some_and(|m| m.mmproj.is_none())
    }

    /// A copy added from a file, outside its own folder and without its vision projector, moved
    /// into its own folder, so the projector can go beside it (a projector is found next to its
    /// model). A link stays a link to the same file.
    fn gather(&self, ws: &Workspace) -> Result<()> {
        let dest = self.dest(ws);
        let Some(installed) = self.installed(ws) else { return Ok(()) };
        if installed.mmproj.is_some() || installed.path == dest || dest.exists() || dest.is_symlink() {
            return Ok(());
        }
        std::fs::create_dir_all(dest.parent().context("no folder")?)?;
        let from = &installed.path;
        let moved = match std::fs::read_link(from) {
            // A link someone made by hand may point somewhere relative to where it is.
            #[cfg(unix)]
            Ok(target) if target.is_relative() => {
                let target = from.parent().context("no folder")?.join(target);
                std::os::unix::fs::symlink(&target, &dest).and_then(|()| std::fs::remove_file(from))
            }
            _ => std::fs::rename(from, &dest),
        };
        moved.with_context(|| format!("moving {} into {}", from.display(), crate::fsutil::display(&dest)))
    }

    /// Stops before a download that wouldn't fit on the disk.
    pub fn check_space(&self, ws: &Workspace) -> Result<()> {
        let need = self.missing(ws).iter().map(|(f, _)| f.size).sum::<u64>().saturating_sub(self.downloaded(ws));
        if let Some(free) = crate::fsutil::free_space(&ws.models_dir())
            && free < need + (1 << 30)
        {
            bail!(
                "{} needs {:.1} GB free, and the disk with the models folder has {:.1} GB.",
                self.name,
                need as f64 / 1e9,
                free as f64 / 1e9
            );
        }
        Ok(())
    }

    /// Downloads the model and its vision projector into the models folder (what isn't there
    /// yet), picking up a stopped download where it left off and checking each file against the
    /// catalog's SHA-256 before it's used. `progress` gets the bytes downloaded and the total.
    pub async fn download(&self, ws: &Workspace, progress: &mut (dyn FnMut(u64, u64) + Send)) -> Result<ModelFile> {
        self.check_space(ws)?;
        self.gather(ws)?;
        let dest = self.dest(ws);
        let missing = self.missing(ws);
        let total: u64 = missing.iter().map(|(f, _)| f.size).sum();
        let mut before = 0;
        for (file, path) in missing {
            let mut each = |done: u64, _: Option<u64>| progress(before + done, total);
            if let Err(e) = crate::pack::fetch::fetch(&file.url, &path, &file.sha256, &mut each).await {
                // Keeps what's downloaded for next time; removes the folder only if there's none.
                if let Some(dir) = dest.parent() {
                    let _ = std::fs::remove_dir(dir);
                }
                return Err(e);
            }
            before += file.size;
        }
        Ok(super::describe(&dest))
    }
}

/// The computer's memory, in bytes.
pub fn total_memory() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let mut bytes: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        // SAFETY: hw.memsize is a 64-bit integer, and `len` says how much room there is.
        let ok = unsafe {
            libc::sysctlbyname(c"hw.memsize".as_ptr(), (&raw mut bytes).cast(), &mut len, std::ptr::null_mut(), 0)
        };
        (ok == 0 && bytes > 0).then_some(bytes)
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: sysinfo fills in the struct it's given.
        let mut info: libc::sysinfo = unsafe { std::mem::zeroed() };
        let ok = unsafe { libc::sysinfo(&mut info) };
        (ok == 0).then(|| info.totalram as u64 * info.mem_unit as u64).filter(|&b| b > 0)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        // SAFETY: the struct is zeroed apart from its length, as the call requires.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
        (ok != 0 && status.ullTotalPhys > 0).then_some(status.ullTotalPhys)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn model(id: &str, memory: u64) -> CatalogModel {
        CatalogModel {
            id: id.into(),
            name: id.into(),
            maker: String::new(),
            description: String::new(),
            license: String::new(),
            page: String::new(),
            memory,
            evals: String::new(),
            file: ModelDownload {
                name: format!("{id}-Q4_K_M.gguf"),
                url: String::new(),
                size: 1,
                sha256: String::new(),
            },
            vision: None,
        }
    }

    #[test]
    fn suggests_the_first_model_that_fits() {
        let c =
            Catalog { format: 1, models: vec![model("big", 64), model("mid", 32), model("small", 16)], voice: vec![] };
        assert_eq!(c.recommended(Some(64 * GIB)).unwrap().id, "big");
        assert_eq!(c.recommended(Some(36 * GIB)).unwrap().id, "mid");
        // A 16 GB Linux machine reports a little less than 16 GiB.
        assert_eq!(c.recommended(Some(15 * GIB + GIB / 2)).unwrap().id, "small");
        assert!(c.recommended(Some(8 * GIB)).is_none());
        assert_eq!(c.recommended(None).unwrap().id, "big");
        assert_eq!(c.find("MID").unwrap().id, "mid");
    }

    #[test]
    fn the_built_in_catalog_pins_each_file() {
        let c = Catalog::built_in();
        assert!(!c.models.is_empty(), "models/catalog.json didn't parse");
        let mut ids = std::collections::HashSet::new();
        for m in &c.models {
            assert!(ids.insert(&m.id), "{} is listed twice", m.id);
            assert!(m.memory > 0 && m.file.size > 0, "{}", m.id);
            assert!(m.file.name.ends_with(".gguf"), "{}", m.id);
            assert!(m.file.sha256.len() == 64 && m.file.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", m.id);
            // The address names a commit, so the file can't change under the checksum.
            let (_, rest) = m.file.url.split_once("/resolve/").expect("a Hugging Face file address");
            let (commit, file) = rest.split_once('/').unwrap();
            assert!(commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()), "{}", m.id);
            assert_eq!(file, m.file.name);
            // Its vision projector, from the same commit.
            let v = m.vision.as_ref().unwrap_or_else(|| panic!("{} has no vision projector", m.id));
            assert!(v.name.starts_with("mmproj") && v.name.ends_with(".gguf") && v.size > 0, "{}", m.id);
            assert!(v.sha256.len() == 64 && v.sha256.chars().all(|c| c.is_ascii_hexdigit()), "{}", m.id);
            assert_eq!(v.url, m.file.url.replace(&m.file.name, &v.name), "{}", m.id);
        }
    }

    #[test]
    fn a_model_downloaded_without_its_projector_can_get_it_alone() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let mut m = model("tiny", 8);
        m.vision = Some(ModelDownload {
            name: "mmproj-tiny-BF16.gguf".into(),
            url: String::new(),
            size: 2,
            sha256: String::new(),
        });
        assert_eq!(m.size(), 3);
        assert!(!m.vision_missing(&ws));
        let dir = m.dest(&ws).parent().unwrap().to_owned();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(m.dest(&ws), b"x").unwrap();
        assert!(m.vision_missing(&ws));
        // Only the projector is left to download, and a stopped download of it counts.
        std::fs::write(dir.join("mmproj-tiny-BF16.gguf.part"), b"y").unwrap();
        assert_eq!(m.missing(&ws).len(), 1);
        assert_eq!(m.downloaded(&ws), 1);
        std::fs::write(dir.join("mmproj-tiny-BF16.gguf"), b"yy").unwrap();
        assert!(!m.vision_missing(&ws) && m.missing(&ws).is_empty());
        // The engine finds it beside the model.
        assert_eq!(super::super::describe(&m.dest(&ws)).mmproj, Some(dir.join("mmproj-tiny-BF16.gguf")));
    }

    #[test]
    fn a_model_added_from_a_file_moves_into_its_folder_for_its_projector() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let mut m = model("tiny", 8);
        m.vision = Some(ModelDownload {
            name: "mmproj-tiny-BF16.gguf".into(),
            url: String::new(),
            size: 2,
            sha256: String::new(),
        });
        // A copy added from a file sits at the top of the models folder, with another model.
        std::fs::create_dir_all(ws.models_dir()).unwrap();
        std::fs::write(ws.models_dir().join("tiny-Q4_K_M.gguf"), b"x").unwrap();
        std::fs::write(ws.models_dir().join("other-Q4_K_M.gguf"), b"o").unwrap();
        assert!(m.vision_missing(&ws));
        m.gather(&ws).unwrap();
        assert!(m.dest(&ws).is_file() && !ws.models_dir().join("tiny-Q4_K_M.gguf").exists());
        assert_eq!(m.missing(&ws).len(), 1, "only the projector is left to download");
        assert!(ws.models_dir().join("other-Q4_K_M.gguf").is_file(), "other models stay");

        // A link added from a file stays a link to the same file, even a relative one.
        #[cfg(unix)]
        {
            let elsewhere = tempfile::tempdir().unwrap();
            let file = elsewhere.path().join("tiny-Q4_K_M.gguf");
            std::fs::write(&file, b"linked").unwrap();
            std::fs::remove_dir_all(m.dest(&ws).parent().unwrap()).unwrap();
            let link = ws.models_dir().join("tiny-Q4_K_M.gguf");
            let relative = pathdiff(&file, &ws.models_dir());
            std::os::unix::fs::symlink(&relative, &link).unwrap();
            assert!(m.vision_missing(&ws));
            m.gather(&ws).unwrap();
            assert!(m.dest(&ws).is_symlink() && !link.exists() && !link.is_symlink());
            assert_eq!(std::fs::read(m.dest(&ws)).unwrap(), b"linked");
        }
    }

    /// `to` as a path relative to the folder `from`.
    #[cfg(unix)]
    fn pathdiff(to: &Path, from: &Path) -> PathBuf {
        let to = dunce::canonicalize(to).unwrap();
        let from = dunce::canonicalize(from).unwrap();
        let common = to.components().zip(from.components()).take_while(|(a, b)| a == b).count();
        let mut out = PathBuf::new();
        for _ in from.components().skip(common) {
            out.push("..");
        }
        out.extend(to.components().skip(common));
        out
    }

    #[test]
    fn knows_the_computers_memory() {
        assert!(total_memory().is_some_and(|b| b > GIB));
    }

    #[test]
    fn finds_an_installed_copy_by_file_name() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open(dir.path()).unwrap();
        let m = model("tiny", 8);
        assert!(m.installed(&ws).is_none());
        let other = ws.models_dir().join("elsewhere");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("tiny-Q4_K_M.gguf"), b"GGUF").unwrap();
        assert_eq!(m.installed(&ws).unwrap().name, "tiny-Q4_K_M");
        assert_eq!(m.dest(&ws), ws.models_dir().join("tiny").join("tiny-Q4_K_M.gguf"));
    }
}
