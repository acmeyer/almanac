//! Finding model files (GGUF) in the models folder, and downloading recommended ones ([`catalog`]).

pub mod catalog;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::workspace::Workspace;

#[derive(Debug, Clone)]
pub struct ModelFile {
    /// The file name without `.gguf`, used to pick it.
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    /// A vision projector found next to it, for models that can see images.
    pub mmproj: Option<PathBuf>,
}

pub(crate) fn is_model(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    let lower = name.to_ascii_lowercase();
    if !lower.ends_with(".gguf") || lower.starts_with("mmproj") || lower.starts_with('.') {
        return false;
    }
    // A model split into parts loads from its first part.
    match lower.rfind("-of-") {
        Some(i) if lower[..i].ends_with(|c: char| c.is_ascii_digit()) => lower[..i].ends_with("-00001"),
        _ => true,
    }
}

pub(crate) fn describe(path: &Path) -> ModelFile {
    let name = path.file_name().unwrap().to_string_lossy();
    let name = name.strip_suffix(".gguf").unwrap_or(&name).to_string();
    let mmproj = path.parent().and_then(|dir| {
        std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().starts_with("mmproj") && n.ends_with(".gguf"))
        })
    });
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    ModelFile { name, path: path.to_owned(), bytes, mmproj }
}

/// Adds a model file to the models folder: copied, or linked where it is (for a model on an
/// external drive). On Windows a link must be on the same drive.
pub fn add(ws: &Workspace, path: &Path, link: bool) -> Result<ModelFile> {
    if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("gguf")) {
        bail!("{} isn't a .gguf model file", path.display());
    }
    let src = dunce::canonicalize(path).with_context(|| format!("{} doesn't exist", path.display()))?;
    let name = src.file_name().context("no file name")?;
    let dest = ws.models_dir().join(name);
    if dest.exists() || dest.is_symlink() {
        bail!("{} is already in the models folder", name.to_string_lossy());
    }
    std::fs::create_dir_all(ws.models_dir())?;
    if link {
        #[cfg(unix)]
        std::os::unix::fs::symlink(&src, &dest)?;
        #[cfg(windows)]
        std::fs::hard_link(&src, &dest)
            .context("linking (on Windows the model must be on the same drive as Almanac's folder; copy it instead)")?;
    } else {
        // Copy to a temporary name first, so a stopped copy never looks like a model.
        let partial = dest.with_extension("gguf.partial");
        std::fs::copy(&src, &partial).with_context(|| format!("copying {}", src.display()))?;
        std::fs::rename(&partial, &dest)?;
    }
    Ok(describe(&dest))
}

/// Every model in the models folder (and its subfolders), sorted by name.
pub fn list(ws: &Workspace) -> Vec<ModelFile> {
    let mut found: Vec<ModelFile> = ignore::WalkBuilder::new(ws.models_dir())
        .standard_filters(false)
        .max_depth(Some(4))
        .build()
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file() || t.is_symlink()) && is_model(e.path()))
        .map(|e| describe(e.path()))
        .collect();
    found.sort_by_key(|a| a.name.to_lowercase());
    found
}

/// The model to use: `choice` is a path, a name from the models folder (or the start of one),
/// or empty for the setting in settings.toml, else the only (or first) model there is.
pub fn resolve(ws: &Workspace, choice: &str) -> Result<ModelFile> {
    let choice = if choice.is_empty() { ws.settings.model.as_str() } else { choice };
    let as_path = crate::settings::expand_home(choice);
    if !choice.is_empty() && as_path.extension().is_some_and(|e| e == "gguf") && as_path.is_file() {
        return Ok(describe(&as_path));
    }
    let models = list(ws);
    if models.is_empty() {
        bail!(
            "No models yet. Put a .gguf file in {} or run `almanac models add PATH`.",
            crate::fsutil::display(&ws.models_dir())
        );
    }
    if choice.is_empty() {
        return Ok(models[0].clone());
    }
    let want = choice.to_lowercase();
    let want = want.strip_suffix(".gguf").unwrap_or(&want);
    if let Some(m) = models.iter().find(|m| m.name.to_lowercase() == want) {
        return Ok(m.clone());
    }
    let matches: Vec<_> = models.iter().filter(|m| m.name.to_lowercase().contains(want)).collect();
    match matches.as_slice() {
        [one] => Ok((*one).clone()),
        [] => bail!("No model called {choice:?}. Run `almanac models` to see the ones you have."),
        many => bail!(
            "{choice:?} could mean {}. Use more of the name.",
            many.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_models_and_first_parts() {
        assert!(is_model(Path::new("Qwen-Q4_K_M.gguf")));
        assert!(!is_model(Path::new("mmproj-Qwen-BF16.gguf")));
        assert!(is_model(Path::new("big-Q4-00001-of-00003.gguf")));
        assert!(!is_model(Path::new("big-Q4-00002-of-00003.gguf")));
        assert!(!is_model(Path::new("notes.txt")));
    }
}
