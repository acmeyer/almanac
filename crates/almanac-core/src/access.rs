//! What the assistant may see and change: the workspace, plus folders the person granted.
//!
//! File tools check every path here, after resolving symlinks and `..`. Commands get the same
//! limits from the sandbox, built from [`Access::sandbox_policy`].

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::fsutil;
use crate::sandbox::Policy;
use crate::settings::{Grant, Mode};
use crate::workspace::Workspace;

#[derive(Debug, Clone, PartialEq)]
pub struct Root {
    pub path: PathBuf,
    pub write: bool,
    pub network: bool,
    /// How it's described to the model and the person.
    pub label: String,
}

#[derive(Debug, Clone)]
pub struct Access {
    pub workspace: PathBuf,
    pub roots: Vec<Root>,
    /// Never writable, whatever is granted: Almanac's settings, indexes and state.
    pub protected: Vec<PathBuf>,
    /// Extra folders commands may read (toolchains), from settings.
    pub command_read_paths: Vec<PathBuf>,
    pub mode: Mode,
}

/// Checks that a folder can be granted in every chat: it exists, is a folder, and (when
/// writable) doesn't hold Almanac's own folder. Returns the grant with the folder's real path.
pub fn check_grant(ws: &Workspace, path: &Path, write: bool, network: bool) -> Result<Grant> {
    let real = dunce::canonicalize(path).with_context(|| format!("{} doesn't exist", path.display()))?;
    if !real.is_dir() {
        bail!("{} isn't a folder", path.display());
    }
    let grant = Grant { path: real.to_string_lossy().to_string(), write, network };
    let mut settings = ws.settings.clone();
    settings.grants.retain(|g| g.path != grant.path);
    settings.grants.push(grant.clone());
    Access::new(&Workspace { root: ws.root.clone(), settings }, &[], Mode::Ask)?;
    Ok(grant)
}

impl Access {
    /// The workspace and every grant: those in settings.toml, then `session` ones for this chat.
    pub fn new(ws: &Workspace, session: &[Grant], mode: Mode) -> Result<Access> {
        let root = ws.root.clone();
        let mut roots = vec![
            Root { path: root.clone(), write: false, network: false, label: "your workspace".into() },
            Root { path: ws.notes_dir(), write: true, network: false, label: "your notes".into() },
            Root { path: ws.artifacts_dir(), write: true, network: false, label: "things you make".into() },
            Root { path: ws.memory_path(), write: true, network: false, label: "your memory".into() },
        ];
        let protected = [
            ws.settings_path(),
            ws.state_dir(),
            ws.libraries_dir(),
            ws.chats_dir(),
            ws.attachments_dir(),
            ws.packs_dir(),
            ws.models_dir(),
        ]
        .iter()
        .map(|path| fsutil::resolve(path))
        .collect::<Result<Vec<_>>>()?;
        for g in ws.settings.grants.iter().chain(session) {
            let path = crate::settings::expand_home(&g.path);
            let Ok(real) = dunce::canonicalize(&path) else { continue }; // a folder that's gone (an unplugged drive)
            if mode != Mode::ReadOnly && g.write && root.starts_with(&real) {
                bail!(
                    "{} contains Almanac's own folder, so it can't be granted with write access. Grant a folder inside it instead.",
                    real.display()
                );
            }
            roots.retain(|r| r.path != real);
            let label = if mode != Mode::ReadOnly && g.write { "read and write" } else { "read-only" };
            roots.push(Root { path: real, write: g.write, network: g.network, label: label.into() });
        }
        // A command can use every writable root. Neither sandbox can simply
        // subtract a nested read-only grant from those permissions as configured.
        for writable in roots.iter().filter(|r| mode != Mode::ReadOnly && r.write) {
            let path = &writable.path;
            if let Some(data) = protected.iter().find(|p| path.starts_with(p) || p.starts_with(path)) {
                bail!(
                    "Can't give write access to {}. It overlaps Almanac's own data at {}.",
                    path.display(),
                    data.display()
                );
            }
            if let Some(child) = roots.iter().find(|r| !r.write && r.path.starts_with(path)) {
                bail!(
                    "Can't give write access to {} and keep {} read-only. Grant separate folders instead.",
                    path.display(),
                    child.path.display()
                );
            }
        }
        let command_read_paths = ws
            .settings
            .sandbox
            .read_paths
            .iter()
            .filter_map(|p| dunce::canonicalize(crate::settings::expand_home(p)).ok())
            .collect();
        Ok(Access { workspace: root, roots, protected, command_read_paths, mode })
    }

    /// A path the model gave, made absolute (relative to `cwd`) and resolved.
    pub fn resolve(&self, cwd: &Path, input: &str) -> Result<PathBuf> {
        let input = input.trim();
        if input.is_empty() {
            bail!("no path given");
        }
        let p = crate::settings::expand_home(input);
        let p = if p.is_absolute() { p } else { cwd.join(p) };
        fsutil::resolve(&p)
    }

    /// The most specific root holding a path.
    fn root_for(&self, path: &Path) -> Option<&Root> {
        self.roots.iter().filter(|r| path.starts_with(&r.path)).max_by_key(|r| r.path.components().count())
    }

    pub fn can_read(&self, path: &Path) -> bool {
        self.root_for(path).is_some()
    }

    pub fn is_protected(&self, path: &Path) -> bool {
        self.protected.iter().any(|p| path.starts_with(p))
    }

    pub fn check_read(&self, cwd: &Path, input: &str) -> Result<PathBuf> {
        let path = self.resolve(cwd, input)?;
        if !self.can_read(&path) {
            bail!(
                "{} is outside the folders you can see. Ask the person to grant access if you need it.",
                path.display()
            );
        }
        Ok(path)
    }

    pub fn check_write(&self, cwd: &Path, input: &str) -> Result<PathBuf> {
        let path = self.resolve(cwd, input)?;
        if self.mode == Mode::ReadOnly {
            bail!("This chat is read-only: you can't change files.");
        }
        if self.is_protected(&path) {
            bail!("{} is Almanac's own data; you can't change it.", path.display());
        }
        match self.root_for(&path) {
            None => bail!(
                "{} is outside the folders you can see. Ask the person to grant access if you need it.",
                path.display()
            ),
            Some(r) if !r.write => {
                bail!("{} is read-only for you. In your workspace, write in notes/ or artifacts/.", path.display())
            }
            Some(_) => Ok(path),
        }
    }

    /// Whether commands run with `cwd` inside it may use the network.
    pub fn network_for(&self, cwd: &Path) -> bool {
        self.root_for(cwd).is_some_and(|r| r.network)
    }

    pub fn sandbox_policy(&self, cwd: &Path, tmp_dir: PathBuf, home_dir: PathBuf) -> Policy {
        let mut readable: Vec<PathBuf> = self.roots.iter().filter(|r| !r.write).map(|r| r.path.clone()).collect();
        readable.extend(self.command_read_paths.iter().cloned());
        let writable = if self.mode == Mode::ReadOnly {
            readable.extend(self.roots.iter().filter(|r| r.write).map(|r| r.path.clone()));
            Vec::new()
        } else {
            self.roots.iter().filter(|r| r.write).map(|r| r.path.clone()).collect()
        };
        Policy {
            readable,
            writable,
            protected: self.protected.clone(),
            network: self.network_for(cwd),
            tmp_dir,
            home_dir,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grants_cant_make_protected_or_read_only_folders_writable() {
        let home = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let project = home.path().join("project");
        let docs = project.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let grant = |path: &Path, write| Grant { path: path.to_string_lossy().into(), write, network: false };
        for grants in [[grant(&project, true), grant(&docs, false)], [grant(&docs, false), grant(&project, true)]] {
            assert!(Access::new(&ws, &grants, Mode::Auto).is_err());
            let access = Access::new(&ws, &grants, Mode::ReadOnly).unwrap();
            assert!(access.check_write(&project, "test").is_err());
            assert!(access.sandbox_policy(&project, PathBuf::new(), PathBuf::new()).writable.is_empty());
        }
        // A read-only parent and a writable child can be represented.
        assert!(Access::new(&ws, &[grant(&project, false), grant(&docs, true)], Mode::Ask).is_ok());
        for dir in [ws.chats_dir(), ws.libraries_dir(), ws.state_dir(), ws.models_dir(), ws.packs_dir()] {
            assert!(check_grant(&ws, &dir, true, false).is_err());
            assert!(check_grant(&ws, &dir, false, false).is_ok());
        }
        // Persistent grants must also work in chats that can write.
        ws.settings.agent.mode = Mode::ReadOnly;
        ws.settings.models_dir = docs.to_string_lossy().into();
        assert!(check_grant(&ws, &project, true, false).is_err());
        let child = docs.join("model");
        std::fs::create_dir(&child).unwrap();
        assert!(Access::new(&ws, &[grant(&child, true)], Mode::Ask).is_err());
    }

    #[test]
    fn grants_and_protection() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let project = home.path().join("project");
        let docs = home.path().join("docs");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        let grants = [
            Grant { path: project.to_string_lossy().into(), write: true, network: true },
            Grant { path: docs.to_string_lossy().into(), write: false, network: false },
        ];
        let a = Access::new(&ws, &grants, Mode::Ask).unwrap();
        let cwd = ws.root.clone();
        assert!(a.check_write(&cwd, "notes/today.md").is_ok());
        assert!(a.check_write(&cwd, "memory.md").is_ok());
        assert!(a.check_write(&cwd, "settings.toml").is_err());
        assert!(a.check_write(&cwd, "notes/../settings.toml").is_err());
        assert!(a.check_write(&cwd, "libraries/x/library.toml").is_err());
        assert!(a.check_read(&cwd, "settings.toml").is_ok());
        assert!(a.check_write(&cwd, &format!("{}/src/main.rs", project.display())).is_ok());
        assert!(a.check_write(&cwd, &format!("{}/a.txt", docs.display())).is_err());
        assert!(a.check_read(&cwd, &format!("{}/a.txt", docs.display())).is_ok());
        assert!(a.check_read(&cwd, "/etc/passwd").is_err());
        assert!(a.network_for(&dunce::canonicalize(&project).unwrap()));
        assert!(!a.network_for(&ws.root));

        // A symlink in a writable folder can't lead outside it.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&docs, ws.notes_dir().join("sneaky")).unwrap();
            assert!(a.check_write(&cwd, "notes/sneaky/x.txt").is_err());
        }

        let ro = Access::new(&ws, &grants, Mode::ReadOnly).unwrap();
        assert!(ro.check_write(&cwd, "notes/a.md").is_err());
        let policy = ro.sandbox_policy(&ws.root, ws.state_dir().join("tmp"), ws.sandbox_home());
        assert!(policy.writable.is_empty());

        // Granting a folder that holds the workspace with write access is refused.
        let bad = [Grant { path: home.path().to_string_lossy().into(), write: true, network: false }];
        assert!(Access::new(&ws, &bad, Mode::Ask).is_err());
    }
}
