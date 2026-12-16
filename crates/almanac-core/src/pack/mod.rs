//! Packs: ready-made libraries. A pack is one SQLite file (`<slug>.almanac`) holding a library
//! index and its manifest (name, version, license, sources), so it can be used wherever it is,
//! such as on an external drive. Packs are built from recipes in `packs/recipes/` by [`build`],
//! and published compressed, in parts, by [`release`].

pub mod build;
pub mod fetch;
pub mod html;
pub mod mindtouch;
pub mod recipe;
pub mod release;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::library::index::Index;
use crate::zim::{Target, Zim};

/// A pack file's extension.
pub const EXTENSION: &str = "almanac";
/// The `meta` key holding a pack's manifest (JSON).
pub const MANIFEST_KEY: &str = "pack";

/// What a pack is: shown when choosing packs, and kept inside the pack file.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Manifest {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub license: String,
    /// Some of it may only be used non-commercially.
    #[serde(default)]
    pub noncommercial: bool,
    /// When it was built (YYYY-MM-DD).
    #[serde(default)]
    pub built: String,
    #[serde(default)]
    pub docs: u64,
    #[serde(default)]
    pub passages: u64,
    #[serde(default)]
    pub sources: Vec<SourceInfo>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceInfo {
    pub name: String,
    #[serde(default)]
    pub about: String,
    pub license: String,
    #[serde(default)]
    pub noncommercial: bool,
    #[serde(default)]
    pub home: String,
    #[serde(default)]
    pub docs: u64,
}

/// A pack's manifest, read from its file.
pub fn read_manifest(path: &Path) -> Result<Manifest> {
    let idx = Index::open_read_only(path)?;
    let json = idx.meta(MANIFEST_KEY)?.with_context(|| format!("{} isn't an Almanac pack", path.display()))?;
    serde_json::from_str(&json).with_context(|| format!("{} has a damaged manifest", path.display()))
}

/// Pack files in a folder, by name.
pub fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == EXTENSION) && p.is_file())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// What's in a ZIM archive, for `almanac pack inspect`.
#[derive(Debug, Clone, Serialize)]
pub struct ZimSummary {
    pub metadata: BTreeMap<String, String>,
    pub entries: u32,
    /// Pages and files by type, in the content namespace (redirects not counted).
    pub types: Vec<(String, u64)>,
    pub redirects: u64,
    /// How many entries the archive marks as articles, if it says.
    pub articles: Option<usize>,
    /// The first few articles' paths and titles.
    pub sample: Vec<(String, String)>,
}

pub fn inspect_zim(path: &Path, sample: usize) -> Result<ZimSummary> {
    let z = Zim::open(path)?;
    let mut metadata = BTreeMap::new();
    for key in [
        "Name",
        "Title",
        "Description",
        "Language",
        "Creator",
        "Publisher",
        "Date",
        "Source",
        "License",
        "Flavour",
        "Tags",
        "Scraper",
    ] {
        if let Some(v) = z.metadata(key)? {
            metadata.insert(key.to_owned(), v);
        }
    }
    let ns = z.content_namespace();
    let mut types: BTreeMap<String, u64> = BTreeMap::new();
    let mut redirects = 0;
    for i in 0..z.entry_count() {
        let e = z.entry(i)?;
        if e.namespace != ns {
            continue;
        }
        match e.target {
            Target::Blob { mime, .. } => *types.entry(z.mime(mime).to_owned()).or_default() += 1,
            Target::Redirect(_) => redirects += 1,
            Target::None => {}
        }
    }
    let mut types: Vec<_> = types.into_iter().collect();
    types.sort_by_key(|t| std::cmp::Reverse(t.1));
    let front = z.front_articles()?;
    let mut out = Vec::new();
    match &front {
        Some(list) => {
            let step = (list.len() / sample.max(1)).max(1);
            for &i in list.iter().step_by(step).take(sample) {
                let e = z.entry(i)?;
                out.push((e.path, e.title));
            }
        }
        None => {
            for i in 0..z.entry_count() {
                let e = z.entry(i)?;
                if let Target::Blob { mime, .. } = e.target
                    && e.namespace == ns
                    && z.mime(mime).starts_with("text/html")
                {
                    out.push((e.path, e.title));
                    if out.len() >= sample {
                        break;
                    }
                }
            }
        }
    }
    Ok(ZimSummary {
        metadata,
        entries: z.entry_count(),
        types,
        redirects,
        articles: front.map(|f| f.len()),
        sample: out,
    })
}

/// One page of a ZIM archive as a pack would have it: its title and cleaned text (or, with
/// `raw`, its HTML).
pub fn zim_page(path: &Path, page: &str, drop: &[String], raw: bool) -> Result<(String, String)> {
    let z = Zim::open(path)?;
    let ns = z.content_namespace();
    let e = z.find(ns, page)?.ok_or_else(|| anyhow::anyhow!("{page} isn't in {}", path.display()))?;
    let (_, bytes) = z.content(&e)?;
    if raw {
        return Ok((e.title, String::from_utf8_lossy(&bytes).into_owned()));
    }
    let text = html::Cleaner::new(drop)?.text(&bytes)?;
    Ok((e.title, text))
}

/// A recipe for turning a Kiwix archive you already have into a pack, read where it is. Its
/// name, description and license come from the archive; links to the original site are
/// guessed from the tool that made it.
pub fn recipe_for_zim(path: &Path, name: Option<&str>) -> Result<recipe::Recipe> {
    let z = Zim::open(path)?;
    let meta = |k: &str| z.metadata(k).ok().flatten().filter(|v| v != "-").unwrap_or_default();
    let (title, archive_name, scraper, site) = (meta("Title"), meta("Name"), meta("Scraper"), meta("Source"));
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let name = name.map(str::to_owned).unwrap_or_else(|| if title.is_empty() { stem.clone() } else { title.clone() });
    let license = match meta("License") {
        l if !l.is_empty() => l,
        _ => format!(
            "As published by {}",
            if meta("Creator").is_empty() { "its creator".into() } else { meta("Creator") }
        ),
    };
    let host = archive_name.split('_').next().unwrap_or_default().to_owned();
    let mut source = recipe::Source {
        name: name.clone(),
        about: meta("Description"),
        license: license.clone(),
        path: path.to_string_lossy().into_owned(),
        // Some archives are collections of documents rather than web pages.
        types: vec!["text/html".into(), "application/pdf".into(), "application/epub+zip".into()],
        ..Default::default()
    };
    if scraper.contains("warc2zim") || scraper.contains("zimit") {
        source.link = "https://{path}".into();
    } else if scraper.contains("sotoki") {
        source.link = format!("https://{host}/{{path}}");
        source.include = vec!["^questions/[0-9]+/".into()];
    } else if scraper.contains("mwoffliner") && !site.is_empty() {
        let site = site.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
        source.link = format!("https://{site}/wiki/{{path}}");
    }
    if scraper.contains("mwoffliner") {
        // Wiki archives mark category pages, which are lists of links, as articles.
        source.exclude = vec!["^(_categories_partials_)?Category:".into()];
    }
    let r = recipe::Recipe {
        slug: crate::library::slugify(if archive_name.is_empty() { &name } else { &archive_name }),
        description: meta("Description"),
        version: meta("Date"),
        license,
        name,
        sources: vec![source],
    };
    r.check()?;
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zim::write::{archive, meta, page};
    use std::sync::atomic::AtomicBool;

    #[test]
    fn a_wiki_archive_you_have_becomes_a_pack_of_its_articles() {
        let dir = tempfile::tempdir().unwrap();
        let zim = dir.path().join("wiki.zim");
        let article = "<html><body><p>Water is a clear liquid that people need to drink every day.</p></body></html>";
        let category = "<html><body><p>Liquids found on Earth.</p><h2>Pages in category</h2><ul><li>Water</li><li>Milk</li><li>Oil</li></ul></body></html>";
        archive(
            &zim,
            &[
                page("Water", "Water", article),
                page("Category:Liquids", "Category:Liquids", category),
                page("_categories_partials_Category:Liquids_pages_1", "Liquids", category),
                meta("Title", "Test Wiki"),
                meta("Scraper", "mwoffliner 2.1.1"),
                meta("Source", "https://en.example.org"),
                meta("License", "CC BY-SA 4.0"),
            ],
            true,
            &["Water", "Category:Liquids", "_categories_partials_Category:Liquids_pages_1"],
        );
        let recipe = recipe_for_zim(&zim, None).unwrap();
        assert_eq!(recipe.sources[0].link, "https://en.example.org/wiki/{path}");
        let opts = build::Options::new(dir.path().join("sources"), dir.path().join("out"));
        let built = build::build(&recipe, &opts, &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(built.manifest.docs, 1, "only the article, not the category pages");
    }
}
