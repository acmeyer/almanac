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
    let mmproj = path.parent().and_then(|dir| projector_for(dir, &name));
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    ModelFile { name, path: path.to_owned(), bytes, mmproj }
}

/// The projector in a folder for the model `name`. A folder such as Downloads can hold several
/// models and their projectors, so it's the one named after this model, else one that isn't
/// named after another model there (such as `mmproj-model-f16.gguf`).
fn projector_for(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut models = Vec::new();
    let mut projectors = Vec::new();
    for path in std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()) {
        let Some(file) = path.file_name().and_then(|n| n.to_str()).map(str::to_lowercase) else { continue };
        if is_model(&path) {
            models.push(file);
        } else if let Some(rest) = file.strip_prefix("mmproj").and_then(|r| r.strip_suffix(".gguf")) {
            // `mmproj-Qwen3.5-9B-BF16` is for `Qwen3.5-9B`: the last part is its own format.
            let rest = rest.trim_start_matches(['-', '_', '.']);
            let of = rest.rsplit_once('-').map_or("", |(of, _)| of).to_owned();
            projectors.push((of, path));
        }
    }
    projectors.sort();
    let name = name.to_lowercase();
    let named = projectors.iter().filter(|(of, _)| name.starts_with(of.as_str())).max_by_key(|(of, _)| of.len());
    named
        .or_else(|| projectors.iter().find(|(of, _)| !models.iter().any(|m| m.starts_with(of.as_str()))))
        .map(|(_, path)| path.clone())
}

/// Adds a model file to the models folder: copied, or linked where it is (for a model on an
/// external drive). On Windows a link must be on the same drive. A vision projector next to it
/// comes along, so the model can still see images.
pub fn add(ws: &Workspace, path: &Path, link: bool) -> Result<ModelFile> {
    if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("gguf")) {
        bail!("{} isn't a .gguf model file", path.display());
    }
    let src = dunce::canonicalize(path).with_context(|| format!("{} doesn't exist", path.display()))?;
    let file = src.file_name().context("no file name")?;
    let found = describe(&src);
    // A projector is found next to its model, so the two get a folder of their own: the one a
    // download of the model would use, or one with its name.
    let dir = match &found.mmproj {
        Some(_) => {
            let catalog = catalog::Catalog::built_in();
            let known = catalog.models.iter().find(|m| m.stem().eq_ignore_ascii_case(&found.name));
            ws.models_dir().join(known.map_or(&found.name, |m| &m.id))
        }
        None => ws.models_dir(),
    };
    let dest = dir.join(file);
    if dest.exists() || dest.is_symlink() || list(ws).iter().any(|m| m.name.eq_ignore_ascii_case(&found.name)) {
        bail!("{} is already in the models folder", file.to_string_lossy());
    }
    std::fs::create_dir_all(&dir)?;
    // The projector goes first, so a stopped copy never leaves a model without it.
    if let Some(projector) = &found.mmproj {
        let beside = dir.join(projector.file_name().context("no file name")?);
        let had = beside.exists();
        let placed = if had { Ok(()) } else { place(projector, &beside, link) };
        if let Err(e) = placed.and_then(|()| place(&src, &dest, link)) {
            if !had {
                let _ = std::fs::remove_file(&beside);
            }
            // Only if it's empty.
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }
    } else {
        place(&src, &dest, link)?;
    }
    Ok(describe(&dest))
}

/// Copies or links one file into the models folder.
fn place(src: &Path, dest: &Path, link: bool) -> Result<()> {
    if link {
        #[cfg(unix)]
        std::os::unix::fs::symlink(src, dest)?;
        #[cfg(windows)]
        std::fs::hard_link(src, dest)
            .context("linking (on Windows the model must be on the same drive as Almanac's folder; copy it instead)")?;
        return Ok(());
    }
    // Copy to a temporary name first, so a stopped copy never looks like a model.
    let partial = dest.with_extension("gguf.partial");
    let copied = std::fs::copy(src, &partial)
        .with_context(|| format!("copying {}", src.display()))
        .and_then(|_| Ok(std::fs::rename(&partial, dest)?));
    if copied.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    copied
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

    /// A workspace, and a folder elsewhere with these files in it, each holding its own name.
    fn setup(files: &[&str]) -> (tempfile::TempDir, Workspace, tempfile::TempDir) {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let from = tempfile::tempdir().unwrap();
        for f in files {
            std::fs::write(from.path().join(f), f).unwrap();
        }
        (home, ws, from)
    }

    fn projector(m: &ModelFile) -> Option<&str> {
        m.mmproj.as_ref().map(|p| p.file_name().unwrap().to_str().unwrap())
    }

    #[test]
    fn adding_a_model_brings_its_projector() {
        for link in [false, true] {
            let (_home, ws, from) = setup(&["Tiny-Q4_K_M.gguf", "mmproj-Tiny-BF16.gguf"]);
            // A model already at the top of the folder doesn't pick up the new one's projector.
            std::fs::write(ws.models_dir().join("Other-Q4_K_M.gguf"), b"o").unwrap();
            // On Windows a link has to be on the same drive, which the temporary folders are.
            let m = add(&ws, &from.path().join("Tiny-Q4_K_M.gguf"), link).unwrap();
            let dir = ws.models_dir().join("Tiny-Q4_K_M");
            assert_eq!(m.path, dir.join("Tiny-Q4_K_M.gguf"));
            assert_eq!(m.mmproj, Some(dir.join("mmproj-Tiny-BF16.gguf")));
            assert_eq!(std::fs::read(m.mmproj.unwrap()).unwrap(), b"mmproj-Tiny-BF16.gguf");
            assert_eq!(resolve(&ws, "tiny").unwrap().mmproj, Some(dir.join("mmproj-Tiny-BF16.gguf")));
            assert_eq!(resolve(&ws, "other").unwrap().mmproj, None);
            assert!(add(&ws, &from.path().join("Tiny-Q4_K_M.gguf"), link).is_err(), "it's already there");
            assert_eq!(list(&ws).len(), 2);
        }
    }

    #[test]
    fn a_model_without_a_projector_is_added_by_itself() {
        let (_home, ws, from) = setup(&["Tiny-Q4_K_M.gguf"]);
        let m = add(&ws, &from.path().join("Tiny-Q4_K_M.gguf"), false).unwrap();
        assert_eq!(m.path, ws.models_dir().join("Tiny-Q4_K_M.gguf"));
        assert_eq!(m.mmproj, None);
    }

    #[test]
    fn a_recommended_model_goes_where_its_download_would() {
        let c = catalog::Catalog::built_in();
        let known = &c.models[0];
        let vision = known.vision.as_ref().unwrap();
        let (_home, ws, from) = setup(&[&known.file.name, &vision.name]);
        let m = add(&ws, &from.path().join(&known.file.name), false).unwrap();
        assert_eq!(m.path, known.dest(&ws));
        assert!(m.mmproj.is_some() && !known.vision_missing(&ws));
    }

    #[test]
    fn picks_the_projector_named_after_the_model() {
        let (_home, _ws, from) = setup(&[
            "Qwen3.5-9B-Q4_K_M.gguf",
            "Qwen3.5-9B-BF16.gguf",
            "Qwen3.8-27B-Q4_K_M.gguf",
            "Llama-8B-Q4_K_M.gguf",
            "mmproj-Qwen3.5-9B-BF16.gguf",
            "mmproj-Qwen3.8-27B-BF16.gguf",
        ]);
        let of = |f: &str| describe(&from.path().join(f));
        assert_eq!(projector(&of("Qwen3.5-9B-Q4_K_M.gguf")), Some("mmproj-Qwen3.5-9B-BF16.gguf"));
        assert_eq!(projector(&of("Qwen3.5-9B-BF16.gguf")), Some("mmproj-Qwen3.5-9B-BF16.gguf"));
        assert_eq!(projector(&of("Qwen3.8-27B-Q4_K_M.gguf")), Some("mmproj-Qwen3.8-27B-BF16.gguf"));
        assert_eq!(projector(&of("Llama-8B-Q4_K_M.gguf")), None, "those are for other models");

        // Names that don't say which model they're for.
        for generic in ["mmproj-BF16.gguf", "mmproj-model-f16.gguf", "mmproj.gguf"] {
            let (_home, _ws, from) = setup(&["Tiny-Q4_K_M.gguf", generic]);
            assert_eq!(projector(&describe(&from.path().join("Tiny-Q4_K_M.gguf"))), Some(generic));
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_add_leaves_nothing_behind() {
        use std::os::unix::fs::PermissionsExt;
        let (_home, ws, from) = setup(&["Tiny-Q4_K_M.gguf", "mmproj-Tiny-BF16.gguf"]);
        let model = from.path().join("Tiny-Q4_K_M.gguf");
        std::fs::set_permissions(&model, std::fs::Permissions::from_mode(0o000)).unwrap();
        if std::fs::read(&model).is_ok() {
            return; // Running as root, which can read anything.
        }
        assert!(add(&ws, &model, false).is_err());
        assert_eq!(std::fs::read_dir(ws.models_dir()).unwrap().count(), 0);
    }
}
