//! The `almanac` command, which comes with the app: where a terminal finds it, and putting it
//! there.
//!
//! The app carries the command beside its own program (`npm run bundle` adds it). Installing it:
//! - macOS: a link at /usr/local/bin/almanac, a folder every terminal searches. macOS asks for an
//!   administrator's password when that folder isn't yours.
//! - Windows: the app's folder goes on your account's PATH.
//! - Linux: the .deb installs it in /usr/bin, where terminals find it already. A build of your own
//!   links it from ~/.local/bin. The AppImage can't offer it: each run unpacks the app to a new
//!   temporary folder, so there's nothing lasting to point at.
//!
//! Because the command is the app's own copy, it updates with the app.

use std::path::{Path, PathBuf};

use anyhow::Context;
use serde::Serialize;

use crate::state::{OrMessage, Res};

#[derive(Serialize, Debug, Default, PartialEq)]
pub struct CommandLine {
    /// Where a terminal finds this app's `almanac`, when it does.
    installed: Option<PathBuf>,
    /// What installing it does, for the button; none where the app can't install it.
    install: Option<String>,
    /// A different `almanac`, which a terminal may find instead.
    other: Option<PathBuf>,
}

const EXE: &str = if cfg!(windows) { "almanac.exe" } else { "almanac" };

/// The `almanac` beside this program, when the app carries one.
fn bundled() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    if std::env::var_os("APPIMAGE").is_some() {
        return None;
    }
    let exe = dunce::canonicalize(std::env::current_exe().ok()?).ok()?;
    let cli = exe.parent()?.join(EXE);
    cli.is_file().then_some(cli)
}

/// Whether this app has the command, and whether a terminal finds it. None hides the setting.
#[tauri::command]
pub async fn command_line() -> Option<CommandLine> {
    tauri::async_runtime::spawn_blocking(|| bundled().map(|cli| status(&cli))).await.ok().flatten()
}

/// Puts the app's `almanac` where a terminal finds it. Returns the new state, unchanged if the
/// password prompt was cancelled.
#[tauri::command]
pub async fn command_line_install() -> Res<Option<CommandLine>> {
    tauri::async_runtime::spawn_blocking(|| {
        let cli = bundled().context("This copy of Almanac doesn't include the almanac command.")?;
        install(&cli)?;
        anyhow::Ok(Some(status(&cli)))
    })
    .await
    .msg()?
    .msg()
}

#[cfg(unix)]
fn status(cli: &Path) -> CommandLine {
    let (installed, other) = look(cli, &search_dirs());
    let install = if cli.parent() == Some(Path::new("/usr/bin")) {
        None // The Linux package's, found already.
    } else if cfg!(target_os = "macos") {
        Some("Adds it to /usr/local/bin. macOS may ask for your password.".into())
    } else {
        Some("Adds a link to it in ~/.local/bin.".into())
    };
    CommandLine { installed, install, other }
}

/// Folders terminals commonly search.
#[cfg(unix)]
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["/usr/local/bin", "/opt/homebrew/bin", "/usr/bin"].map(PathBuf::from).into();
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        dirs.extend([home.join(".local/bin"), home.join("bin")]);
    }
    dirs
}

/// The first `almanac` in `dirs` that is this one, and the first that's a different one.
#[cfg(unix)]
fn look(cli: &Path, dirs: &[PathBuf]) -> (Option<PathBuf>, Option<PathBuf>) {
    let ours = dunce::canonicalize(cli).ok();
    let (mut installed, mut other) = (None, None);
    for at in dirs.iter().map(|d| d.join("almanac")) {
        // A link to a copy that's gone isn't found by a terminal, so it's neither.
        let Ok(real) = dunce::canonicalize(&at) else { continue };
        if Some(&real) == ours.as_ref() {
            installed.get_or_insert(at);
        } else {
            other.get_or_insert(at);
        }
    }
    (installed, other)
}

#[cfg(unix)]
fn install(cli: &Path) -> anyhow::Result<()> {
    let at = if cfg!(target_os = "macos") {
        PathBuf::from("/usr/local/bin/almanac")
    } else {
        PathBuf::from(std::env::var_os("HOME").context("No home folder")?).join(".local/bin/almanac")
    };
    link(cli, &at)
}

/// Makes `at` a link to `cli`, replacing a link that's there but not a file of someone else's.
#[cfg(unix)]
fn link(cli: &Path, at: &Path) -> anyhow::Result<()> {
    if let Ok(m) = at.symlink_metadata()
        && !m.file_type().is_symlink()
    {
        anyhow::bail!(
            "There's already a program at {}. Almanac didn't put it there, so it's left alone: remove it, then try again.",
            at.display()
        );
    }
    let tried = (|| {
        if at.symlink_metadata().is_ok() {
            std::fs::remove_file(at)?;
        }
        if let Some(dir) = at.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::os::unix::fs::symlink(cli, at)
    })();
    match tried {
        Ok(()) => Ok(()),
        #[cfg(target_os = "macos")]
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => as_administrator(cli, at),
        Err(e) => Err(e).with_context(|| format!("Couldn't add {}", at.display())),
    }
}

/// Makes the link with an administrator's password, which macOS asks for.
#[cfg(target_os = "macos")]
fn as_administrator(cli: &Path, at: &Path) -> anyhow::Result<()> {
    let dir = at.parent().context("No folder")?;
    let script = [
        "on run argv",
        "do shell script \"mkdir -p \" & quoted form of item 2 of argv & \" && ln -sfh \" & quoted form of item 1 of argv & \" \" & quoted form of item 3 of argv with prompt \"Almanac wants to add the almanac command to /usr/local/bin, so your terminal can find it.\" with administrator privileges",
        "end run",
    ];
    let out = std::process::Command::new("/usr/bin/osascript")
        .args(script.iter().flat_map(|line| ["-e", line]))
        .args([cli, dir, at])
        .output()
        .context("Couldn't ask for the password")?;
    let error = String::from_utf8_lossy(&out.stderr);
    if out.status.success() || error.contains("(-128)") {
        return Ok(()); // Added, or the password prompt was cancelled.
    }
    anyhow::bail!("Couldn't add {}: {}", at.display(), error.trim())
}

#[cfg(windows)]
fn status(cli: &Path) -> CommandLine {
    let dir = cli.parent().unwrap_or(cli);
    let user = read_path(windows_registry::CURRENT_USER, "Environment").unwrap_or_default();
    let system =
        read_path(windows_registry::LOCAL_MACHINE, r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment")
            .unwrap_or_default();
    let found = on_path(&user, dir, env_var) || on_path(&system, dir, env_var);
    CommandLine {
        installed: found.then(|| cli.to_owned()),
        install: Some("Adds Almanac's folder to your PATH.".into()),
        other: None,
    }
}

/// A key's Path value, unexpanded; empty when it has none.
#[cfg(windows)]
fn read_path(root: &windows_registry::Key, key: &str) -> anyhow::Result<String> {
    let key = root.open(key)?;
    let value = key.values()?.find(|(name, _)| name.eq_ignore_ascii_case("Path"));
    Ok(match value {
        Some((_, value)) => String::try_from(value)?,
        None => String::new(),
    })
}

#[cfg(windows)]
fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(windows)]
fn install(cli: &Path) -> anyhow::Result<()> {
    let dir = cli.parent().context("No folder")?;
    let key = windows_registry::CURRENT_USER.create("Environment")?;
    let path = read_path(windows_registry::CURRENT_USER, "Environment")?;
    if !on_path(&path, dir, env_var) {
        let path = path.trim_end_matches(';');
        let dir = dir.display().to_string();
        let new = if path.is_empty() { dir } else { format!("{path};{dir}") };
        key.set_expand_string("Path", new)?;
        // Tell Explorer, so programs started from now on get the new PATH.
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
        };
        let what: Vec<u16> = "Environment\0".encode_utf16().collect();
        let mut result: usize = 0;
        unsafe {
            SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                0,
                what.as_ptr() as isize,
                SMTO_ABORTIFHUNG,
                5000,
                &mut result,
            )
        };
    }
    Ok(())
}

/// Whether a Windows PATH value lists `dir`, with %VARIABLES% expanded and case ignored.
#[cfg_attr(not(windows), allow(dead_code))]
fn on_path(path: &str, dir: &Path, var: impl Fn(&str) -> Option<String>) -> bool {
    let normal = |s: &str| s.trim().trim_end_matches(['\\', '/']).to_lowercase();
    let dir = normal(&dir.display().to_string());
    path.split(';').any(|entry| {
        let mut expanded = String::new();
        let mut parts = entry.split('%');
        expanded.push_str(parts.next().unwrap_or(""));
        // Between each pair of %s is a variable's name: "%LOCALAPPDATA%\Almanac".
        let mut parts = parts.peekable();
        while let Some(name) = parts.next() {
            match (parts.peek(), var(name)) {
                (Some(_), Some(value)) => {
                    expanded.push_str(&value);
                    expanded.push_str(parts.next().unwrap_or(""));
                }
                _ => {
                    expanded.push('%');
                    expanded.push_str(name);
                }
            }
        }
        normal(&expanded) == dir
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_path_lists_the_folder_however_its_written() {
        let var = |name: &str| (name == "LOCALAPPDATA").then(|| r"C:\Users\ann\AppData\Local".to_owned());
        let dir = Path::new(r"C:\Users\ann\AppData\Local\Almanac");
        assert!(on_path(r"C:\Windows;%LOCALAPPDATA%\Almanac", dir, var));
        assert!(on_path(r"c:\users\ann\appdata\local\almanac\;C:\Tools", dir, var));
        assert!(!on_path(r"C:\Windows;%LOCALAPPDATA%\Almanac2", dir, var));
        assert!(!on_path(r"%MISSING%\Almanac;100%", dir, var));
        assert!(!on_path("", dir, var));
    }

    #[cfg(unix)]
    #[test]
    fn finds_this_command_and_others_and_links_it() {
        let root = tempfile::tempdir().unwrap();
        let (app, bin, local) = (root.path().join("App"), root.path().join("bin"), root.path().join("local"));
        for d in [&app, &bin, &local] {
            std::fs::create_dir_all(d).unwrap();
        }
        let cli = app.join("almanac");
        std::fs::write(&cli, b"").unwrap();
        let dirs = [bin.clone(), local.clone()];
        assert_eq!(look(&cli, &dirs), (None, None));

        // Another copy in one folder, and a link to one that's gone in the other.
        let elsewhere = root.path().join("elsewhere");
        std::fs::write(&elsewhere, b"").unwrap();
        std::os::unix::fs::symlink(&elsewhere, local.join("almanac")).unwrap();
        std::os::unix::fs::symlink(root.path().join("gone"), bin.join("almanac")).unwrap();
        assert_eq!(look(&cli, &dirs), (None, Some(local.join("almanac"))));

        // Linking replaces the dead link.
        link(&cli, &bin.join("almanac")).unwrap();
        assert_eq!(look(&cli, &dirs), (Some(bin.join("almanac")), Some(local.join("almanac"))));
        link(&cli, &bin.join("almanac")).unwrap();

        // A program someone else put there stays.
        let theirs = root.path().join("theirs/almanac");
        std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        std::fs::write(&theirs, b"#!/bin/sh").unwrap();
        let err = link(&cli, &theirs).unwrap_err().to_string();
        assert!(err.contains("Almanac didn't put it there"), "{err}");
        assert_eq!(std::fs::read(&theirs).unwrap(), b"#!/bin/sh");

        // A folder that isn't there yet is made.
        link(&cli, &root.path().join("new/bin/almanac")).unwrap();
        assert_eq!(
            dunce::canonicalize(root.path().join("new/bin/almanac")).unwrap(),
            dunce::canonicalize(&cli).unwrap()
        );
    }
}
