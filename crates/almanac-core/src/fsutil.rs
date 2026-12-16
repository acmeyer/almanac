//! Small file helpers shared by the rest of the core.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};

/// Space free for this user on the disk holding `path` (or its nearest existing parent).
pub fn free_space(path: &Path) -> Option<u64> {
    let mut p = path;
    while !p.exists() {
        p = p.parent()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
        let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
        // SAFETY: `c` is a valid C string and `st` a valid place for the result.
        if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
            return None;
        }
        #[allow(clippy::unnecessary_cast)]
        Some(st.f_bavail as u64 * st.f_frsize as u64)
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let mut free = 0u64;
        // SAFETY: `wide` is a valid, NUL-terminated wide string; the other outputs may be null.
        let ok = unsafe {
            windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok == 0 { None } else { Some(free) }
    }
}

/// Read a previously resolved file path. Validate and read the same handle, even
/// if the directory entry changes after the approval check.
pub(crate) fn read_regular_file(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Don't block opening a pipe while waiting to check the handle type.
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    // On Windows, open normally so OneDrive can hydrate cloud files. Even pinned
    // files can be reparse points. Check where the open actually landed before reading.
    let mut file = opts.open(path)?;
    anyhow::ensure!(file.metadata()?.is_file(), "expected a regular file");
    #[cfg(windows)]
    check_open_path(&file, path)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(windows)]
fn check_open_path(file: &std::fs::File, expected: &Path) -> Result<()> {
    use std::ffi::OsString;
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{FILE_NAME_NORMALIZED, GetFinalPathNameByHandleW, VOLUME_NAME_DOS};

    // Compare to the path approved earlier. Resolving it again here would
    // accept a directory that had since been redirected through a junction.
    let mut buf = vec![0u16; 260];
    loop {
        // SAFETY: file owns the handle and buf has room for the supplied number of UTF-16 units.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if len == 0 {
            return Err(std::io::Error::last_os_error()).context("checking the opened file's path");
        }
        if len >= buf.len() {
            // An insufficient buffer returns the required length including the terminator.
            buf.resize(len + 1, 0);
            continue;
        }
        let actual = PathBuf::from(OsString::from_wide(&buf[..len]));
        anyhow::ensure!(dunce::simplified(&actual) == dunce::simplified(expected), "the file path was redirected");
        return Ok(());
    }
}

/// Writes a file by writing a temporary file next to it and renaming it into place,
/// so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir).with_context(|| format!("writing in {}", dir.display()))?;
    tmp.write_all(bytes)?;
    tmp.flush()?;
    // Keep the existing file's permissions (a script stays executable); a new file gets the
    // usual ones rather than the temporary file's private ones.
    let original = std::fs::metadata(path);
    if let Ok(meta) = &original {
        let _ = std::fs::set_permissions(tmp.path(), meta.permissions());
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o644));
        }
    }
    let _saved = tmp.persist(path).with_context(|| format!("saving {}", path.display()))?;
    #[cfg(windows)]
    if let Ok(meta) = original {
        // persist clears temporary attributes. Restore the user's pin on the saved
        // handle, never by reopening a path that might already have changed.
        // The save has committed, so a metadata failure must not interrupt Undo.
        if let Err(err) = preserve_pin(&meta, &_saved) {
            eprintln!("Saved the file but couldn't preserve its Windows pin: {err}");
        }
    }
    Ok(())
}

#[cfg(windows)]
fn preserve_pin(original: &std::fs::Metadata, saved: &std::fs::File) -> std::io::Result<()> {
    use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_PINNED, FILE_ATTRIBUTE_UNPINNED, FILE_BASIC_INFO, FileBasicInfo,
        SetFileInformationByHandle,
    };

    if original.file_attributes() & FILE_ATTRIBUTE_PINNED == 0 {
        return Ok(());
    }
    // Keep the replacement's own attributes. Copy only "Always keep on this
    // device", never the old placeholder's offline or reparse flags.
    let attrs = saved.metadata()?.file_attributes();
    let info = FILE_BASIC_INFO {
        FileAttributes: (attrs & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_UNPINNED)) | FILE_ATTRIBUTE_PINNED,
        ..Default::default()
    };
    // SAFETY: saved owns the open handle and info is the sized input for FileBasicInfo.
    let ok = unsafe {
        SetFileInformationByHandle(
            saved.as_raw_handle(),
            FileBasicInfo,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Removes `.` and `..` from a path without touching the disk.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => match out.components().next_back() {
                Some(Component::Normal(_)) => {
                    out.pop();
                }
                // `..` at the root stays at the root.
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => out.push(".."),
            },
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The real location of a path that may not exist yet: its deepest existing ancestor is
/// resolved (following symlinks) and the rest appended.
pub fn resolve(path: &Path) -> Result<PathBuf> {
    let path = normalize(path);
    let mut existing = path.as_path();
    let mut rest = Vec::new();
    loop {
        match dunce::canonicalize(existing) {
            Ok(real) => {
                let mut out = real;
                for part in rest.iter().rev() {
                    out.push(part);
                }
                return Ok(out);
            }
            Err(_) => {
                let name = existing.file_name().context("no part of this path exists")?;
                rest.push(name.to_owned());
                existing = existing.parent().context("no part of this path exists")?;
                if existing.as_os_str().is_empty() {
                    existing = Path::new(".");
                }
            }
        }
    }
}

/// Text for a person: the path with the home folder shown as `~`.
pub fn display(path: &Path) -> String {
    if let Some(home) = dirs::home_dir()
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
    }
    path.display().to_string()
}

/// Shortens text to about `max` characters, keeping the start and end.
pub fn clip_middle(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max * 2 / 3).collect();
    let tail_len = max / 3;
    let total = text.chars().count();
    let tail: String = text.chars().skip(total - tail_len).collect();
    let cut = total - head.chars().count() - tail_len;
    format!("{head}\n\n[... {cut} characters cut ...]\n\n{tail}")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn reads_a_regular_file_but_refuses_a_redirected_parent() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("project");
        std::fs::create_dir(&parent).unwrap();
        let file = parent.join("notes.txt");
        std::fs::write(&file, b"ordinary file").unwrap();
        let approved = resolve(&file).unwrap();
        assert_eq!(read_regular_file(&approved).unwrap(), b"ordinary file");

        std::fs::rename(&parent, dir.path().join("moved")).unwrap();
        let status = std::process::Command::new("cmd.exe")
            .current_dir(dir.path())
            .args(["/D", "/C", "mklink", "/J", "project", "moved"])
            .status()
            .unwrap();
        assert!(status.success());
        assert_eq!(std::fs::read(&approved).unwrap(), b"ordinary file");
        let err = read_regular_file(&approved).unwrap_err();
        assert!(err.to_string().contains("redirected"), "{err:#}");
    }

    #[test]
    fn free_space_is_measured_from_the_nearest_existing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let free = free_space(&dir.path().join("not/yet/made")).unwrap();
        assert!(free > 0);
        assert_eq!(free_space(dir.path()).map(|n| n > 0), Some(true));
    }

    #[test]
    fn normalize_drops_dots() {
        assert_eq!(normalize(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
        assert_eq!(normalize(Path::new("/a/../../c")), PathBuf::from("/c"));
    }

    #[test]
    fn resolve_follows_symlinks_for_new_files() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        std::fs::create_dir(&real).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&real, dir.path().join("link")).unwrap();
            let got = resolve(&dir.path().join("link/new/file.txt")).unwrap();
            assert_eq!(got, dunce::canonicalize(&real).unwrap().join("new/file.txt"));
        }
    }

    #[test]
    fn clip_keeps_ends() {
        let s = "a".repeat(50) + &"b".repeat(50);
        let c = clip_middle(&s, 30);
        assert!(c.starts_with("aaaa") && c.ends_with("bbbb") && c.contains("cut"));
    }
}
