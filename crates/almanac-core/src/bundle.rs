//! Finding files that ship next to Almanac: the engine and the PDF library.
//!
//! Installed apps keep them beside the main program, in the app's resource folder (Linux
//! packages put that in `/usr/lib/<app>/`) or, on macOS, in `Contents/Frameworks`. The `almanac`
//! command the app comes with sits beside the main program, so it looks in the same places: in
//! the Linux package that's `/usr/bin/almanac`, with PDFium in `/usr/lib/Almanac/`. A program
//! built from source finds them in the checkout's `engine/bin/`, by looking up from wherever it
//! was built (`target/debug/...`).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static RESOURCE_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Where the installed app keeps the files it ships with, when that's somewhere of its own. The
/// desktop app sets it at startup; the first call wins.
pub fn set_resource_dir(dir: PathBuf) {
    let _ = RESOURCE_DIR.set(dir);
}

pub fn find(names: &[String]) -> Option<PathBuf> {
    if let Some(dir) = RESOURCE_DIR.get()
        && let Some(found) = names.iter().map(|n| dir.join(n)).find(|p| p.is_file())
    {
        return Some(found);
    }
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    search(exe.parent()?, names)
}

/// Looks for the files beside a program in `dir`, and up from there.
fn search(dir: &Path, names: &[String]) -> Option<PathBuf> {
    let mut dir = Some(dir);
    for _ in 0..5 {
        let d = dir?;
        for name in names {
            let candidates = [
                d.join(name),
                d.join("engine/bin").join(name),
                // macOS apps keep libraries in Contents/Frameworks, next to Contents/MacOS.
                d.join("../Frameworks").join(name),
                // The Linux package's resource folder, for the almanac command in /usr/bin.
                d.join("../lib/Almanac").join(name),
            ];
            if let Some(found) = candidates.into_iter().find(|c| c.is_file()) {
                return Some(found);
            }
        }
        dir = d.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_files_in_the_resource_folder() {
        let dir = tempfile::tempdir().unwrap();
        let name = "almanac-bundle-test.lib".to_owned();
        assert_eq!(find(std::slice::from_ref(&name)), None);
        std::fs::write(dir.path().join(&name), b"").unwrap();
        set_resource_dir(dir.path().to_path_buf());
        assert_eq!(find(&["missing".into(), name.clone()]), Some(dir.path().join(&name)));
    }

    #[test]
    fn the_command_line_finds_what_it_needs_in_each_installed_layout() {
        let root = tempfile::tempdir().unwrap();
        let put = |path: &str| {
            let path = root.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"").unwrap();
        };
        let found = |dir: &str, name: &str| {
            let at = search(&root.path().join(dir), &[name.to_owned()])?;
            Some(at.canonicalize().unwrap().strip_prefix(root.path().canonicalize().unwrap()).unwrap().to_owned())
        };
        // The Mac app: Contents/MacOS/almanac.
        put("Almanac.app/Contents/MacOS/llama-server");
        put("Almanac.app/Contents/Frameworks/libpdfium.dylib");
        assert_eq!(
            found("Almanac.app/Contents/MacOS", "llama-server"),
            Some("Almanac.app/Contents/MacOS/llama-server".into())
        );
        assert_eq!(
            found("Almanac.app/Contents/MacOS", "libpdfium.dylib"),
            Some("Almanac.app/Contents/Frameworks/libpdfium.dylib".into())
        );
        // The Linux package: /usr/bin/almanac.
        put("usr/bin/llama-server");
        put("usr/lib/Almanac/libpdfium.so");
        assert_eq!(found("usr/bin", "llama-server"), Some("usr/bin/llama-server".into()));
        assert_eq!(found("usr/bin", "libpdfium.so"), Some("usr/lib/Almanac/libpdfium.so".into()));
        // Windows: everything in the app's folder.
        put("Almanac/llama-server.exe");
        put("Almanac/pdfium.dll");
        assert_eq!(found("Almanac", "pdfium.dll"), Some("Almanac/pdfium.dll".into()));
        assert_eq!(found("Almanac", "missing.dll"), None);
    }
}
