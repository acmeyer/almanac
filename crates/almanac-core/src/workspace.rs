//! The workspace: Almanac's visible folder (`~/Almanac` by default) holding its memory, notes,
//! artifacts, chats, libraries, packs, models and settings.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::settings::{self, Settings};

pub const MEMORY_TEMPLATE: &str =
    "# Memory\n\nWhat Almanac remembers about you, one note per line. Edit or delete lines freely.\n\n";

#[derive(Debug, Clone)]
pub struct Workspace {
    pub root: PathBuf,
    pub settings: Settings,
}

// Upgrade Almanac's own directories in older workspaces. Never chmod the workspace
// itself, a link target or a directory owned by somebody else.
#[cfg(unix)]
fn protect_private_dir(path: &Path) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};

    if path.symlink_metadata()?.is_symlink() {
        return Ok(());
    }
    let dir = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW).open(path)?;
    let meta = dir.metadata()?;
    // SAFETY: geteuid takes no arguments and returns the effective user ID.
    if meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 != 0 {
        dir.set_permissions(std::fs::Permissions::from_mode(meta.mode() & 0o7700))?;
    }
    Ok(())
}

impl Workspace {
    /// `$ALMANAC_HOME`, else `~/Almanac`.
    pub fn default_root() -> PathBuf {
        if let Some(dir) = std::env::var_os("ALMANAC_HOME") {
            return PathBuf::from(dir);
        }
        dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Almanac")
    }

    /// Opens the workspace at `root`, creating whatever is missing.
    pub fn open(root: &Path) -> Result<Workspace> {
        // Keep new workspaces private without changing permissions on an existing root.
        let mut dirs = std::fs::DirBuilder::new();
        dirs.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            dirs.mode(0o700);
        }
        dirs.create(root).with_context(|| format!("creating {}", root.display()))?;
        let root = dunce::canonicalize(root)?;
        let settings_path = root.join("settings.toml");
        if !settings_path.exists() {
            std::fs::write(&settings_path, settings::TEMPLATE)?;
        }
        let settings = Settings::load(&settings_path)?;
        let ws = Workspace { root, settings };
        for dir in [
            ws.notes_dir(),
            ws.artifacts_dir(),
            ws.chats_dir(),
            ws.libraries_dir(),
            ws.packs_dir(),
            ws.models_dir(),
            ws.state_dir(),
            ws.sandbox_home(),
        ] {
            dirs.create(&dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        #[cfg(unix)]
        for dir in [ws.chats_dir(), ws.state_dir()] {
            protect_private_dir(&dir).with_context(|| format!("protecting {}", dir.display()))?;
        }
        if !ws.memory_path().exists() {
            std::fs::write(ws.memory_path(), MEMORY_TEMPLATE)?;
        }
        Ok(ws)
    }

    pub fn settings_path(&self) -> PathBuf {
        self.root.join("settings.toml")
    }
    pub fn memory_path(&self) -> PathBuf {
        self.root.join("memory.md")
    }
    pub fn notes_dir(&self) -> PathBuf {
        self.root.join("notes")
    }
    pub fn artifacts_dir(&self) -> PathBuf {
        self.root.join("artifacts")
    }
    pub fn chats_dir(&self) -> PathBuf {
        self.root.join("chats")
    }
    /// Files and photos attached to chats, a folder for each chat.
    pub fn attachments_dir(&self) -> PathBuf {
        self.root.join("attachments")
    }
    pub fn libraries_dir(&self) -> PathBuf {
        self.root.join("libraries")
    }
    pub fn packs_dir(&self) -> PathBuf {
        Settings::resolve_dir(&self.root, &self.settings.packs_dir)
    }
    pub fn models_dir(&self) -> PathBuf {
        Settings::resolve_dir(&self.root, &self.settings.models_dir)
    }
    /// Internal state: undo history, logs, the workspace's own index.
    pub fn state_dir(&self) -> PathBuf {
        self.root.join(".almanac")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.state_dir().join("logs")
    }
    /// The home folder commands see inside the sandbox, so tools keep their caches and
    /// settings here instead of in the person's real home folder.
    pub fn sandbox_home(&self) -> PathBuf {
        self.state_dir().join("home")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn upgrades_only_private_directories_and_preserves_shared_paths() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(&home.path().join("Almanac")).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        for dir in [&ws.root, &ws.chats_dir(), &ws.state_dir(), &ws.sandbox_home()] {
            assert_eq!(mode(dir), 0o700);
        }
        std::fs::set_permissions(&ws.root, std::fs::Permissions::from_mode(0o750)).unwrap();
        for dir in [ws.chats_dir(), ws.state_dir(), ws.packs_dir()] {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Workspace::open(&ws.root).unwrap();
        assert_eq!(mode(&ws.chats_dir()), 0o700);
        assert_eq!(mode(&ws.state_dir()), 0o700);
        assert_eq!(mode(&ws.packs_dir()), 0o755);
        let link = home.path().join("link");
        std::os::unix::fs::symlink(ws.packs_dir(), &link).unwrap();
        protect_private_dir(&link).unwrap();
        assert_eq!(mode(&ws.packs_dir()), 0o755);
        assert_eq!(mode(&ws.root), 0o750);
    }
}
