//! Recipes: what goes into a pack, where it comes from and under what license. One TOML file
//! per pack in `packs/recipes/`; see `packs/README.md` for the fields.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// The pack's short id, used for its file name (`<slug>.almanac`).
    pub slug: String,
    pub name: String,
    pub description: String,
    /// The pack's version, by date (`2026-12`): a newer one replaces an older one.
    pub version: String,
    /// The pack's license, in a few words. Each document also keeps its source's license.
    pub license: String,
    #[serde(rename = "sources")]
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub name: String,
    /// What it covers, in a few words.
    #[serde(default)]
    pub about: String,
    pub license: String,
    /// The license allows only non-commercial use; packs label these sources.
    #[serde(default)]
    pub noncommercial: bool,
    /// Where it can be read online.
    #[serde(default)]
    pub home: String,
    /// A file to download: a Kiwix archive (`.zim`) or a document (PDF, EPUB, DOCX, HTML, text).
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha256: String,
    /// The name to save the download under (default: the end of its URL).
    #[serde(default)]
    pub file: String,
    /// A file or folder on this computer, instead of `url` (for your own packs).
    #[serde(default)]
    pub path: String,
    /// Several documents to download, instead of `url`.
    #[serde(default)]
    pub files: Vec<File>,
    /// A document's web address: `{path}` is replaced by its path in the archive.
    #[serde(default)]
    pub link: String,
    /// Keep only paths matching one of these patterns (regular expressions).
    #[serde(default)]
    pub include: Vec<String>,
    /// Leave out paths matching any of these.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Kinds of pages to take from an archive (default: `text/html`).
    #[serde(default)]
    pub types: Vec<String>,
    /// Take every HTML page, not only those the archive marks as articles.
    #[serde(default)]
    pub all_pages: bool,
    /// Leave out page elements matching these CSS selectors (menus, banners).
    #[serde(default)]
    pub drop: Vec<String>,
    /// Remove these patterns from titles (such as a site's name).
    #[serde(default)]
    pub title_strip: Vec<String>,
    /// Leave out documents that aren't in English (for sites that mix in translations).
    #[serde(default)]
    pub english: bool,
    /// Leave out documents with fewer words than this.
    #[serde(default)]
    pub min_words: Option<usize>,
    /// Titles for documents that don't have good ones, by path.
    #[serde(default)]
    pub titles: std::collections::BTreeMap<String, String>,
    /// Make each chapter of a PDF its own document, by the PDF's outline, so a long book
    /// gives a passage per chapter to a search instead of one for the whole book.
    #[serde(default)]
    pub chapters: bool,
    /// For a LibreTexts (MindTouch) archive: leave out pages that their book's Detailed
    /// Licensing page lists under a license starting with one of these, case ignored (such as
    /// `"CK-12"`). Every page is kept by default.
    #[serde(default)]
    pub exclude_licenses: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct File {
    pub url: String,
    pub sha256: String,
    /// The name to save it under (default: the end of its URL).
    #[serde(default)]
    pub file: String,
    /// The document's title, if it doesn't give a good one itself.
    #[serde(default)]
    pub title: String,
    /// The page to link it to, when that isn't the download (an API's address, say).
    #[serde(default)]
    pub link: String,
    /// A PDF's chapters, for a source with `chapters = true`, when its own outline is missing
    /// or poorly named: the page each starts on (from 1) and its title, in place of the outline.
    #[serde(default)]
    pub outline: Vec<(usize, String)>,
}

/// A source's patterns, compiled.
pub struct Filters {
    include: Vec<Regex>,
    exclude: Vec<Regex>,
    title_strip: Vec<Regex>,
}

impl Filters {
    pub fn keeps(&self, path: &str) -> bool {
        (self.include.is_empty() || self.include.iter().any(|r| r.is_match(path)))
            && !self.exclude.iter().any(|r| r.is_match(path))
    }

    pub fn title(&self, title: &str) -> String {
        let mut t = title.to_owned();
        for r in &self.title_strip {
            t = r.replace_all(&t, "").into_owned();
        }
        t.trim().to_owned()
    }
}

impl Source {
    pub fn filters(&self) -> Result<Filters> {
        let compile = |list: &[String], what: &str| -> Result<Vec<Regex>> {
            list.iter()
                .map(|p| Regex::new(p).with_context(|| format!("{}: the {what} pattern {p:?} is invalid", self.name)))
                .collect()
        };
        Ok(Filters {
            include: compile(&self.include, "include")?,
            exclude: compile(&self.exclude, "exclude")?,
            title_strip: compile(&self.title_strip, "title_strip")?,
        })
    }

    pub fn is_zim(&self) -> bool {
        let p = if self.path.is_empty() { &self.url } else { &self.path };
        p.to_ascii_lowercase().ends_with(".zim")
    }

    pub fn types(&self) -> Vec<String> {
        if self.types.is_empty() { vec!["text/html".into()] } else { self.types.clone() }
    }

    /// A document's web address, from its path in the archive.
    pub fn link_for(&self, path: &str) -> Option<String> {
        if self.link.is_empty() {
            return None;
        }
        let encoded: String = path
            .chars()
            .map(|c| match c {
                ' ' => "%20".into(),
                '?' => "%3F".into(),
                '#' => "%23".into(),
                '"' => "%22".into(),
                c => c.to_string(),
            })
            .collect();
        Some(self.link.replace("{path}", &encoded))
    }

    /// The files to download: `url`, or each of `files`.
    pub fn downloads(&self) -> Vec<File> {
        let mut out = self.files.clone();
        if !self.url.is_empty() {
            let (url, sha256, file) = (self.url.clone(), self.sha256.clone(), self.file.clone());
            out.insert(0, File { url, sha256, file, title: String::new(), link: String::new(), outline: Vec::new() });
        }
        out
    }
}

impl Recipe {
    pub fn load(path: &Path) -> Result<Recipe> {
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut r: Recipe = toml::from_str(&text).with_context(|| format!("{} has a mistake in it", path.display()))?;
        r.check()?;
        // A source's `path` is relative to the recipe, wherever the command is run from.
        let base = path.parent().unwrap_or(Path::new(""));
        for s in &mut r.sources {
            if !s.path.is_empty() {
                let p = crate::settings::expand_home(&s.path);
                if p.is_relative() {
                    s.path = base.join(p).to_string_lossy().into_owned();
                }
            }
        }
        Ok(r)
    }

    pub fn check(&self) -> Result<()> {
        if self.slug.is_empty() || self.slug != crate::library::slugify(&self.slug) {
            bail!("slug {:?} should be lowercase letters, digits and dashes", self.slug);
        }
        if self.sources.is_empty() {
            bail!("{} has no sources", self.slug);
        }
        for s in &self.sources {
            let kinds = [!s.url.is_empty(), !s.path.is_empty(), !s.files.is_empty()];
            if kinds.iter().filter(|&&k| k).count() != 1 {
                bail!("{}: give one of url, path or files", s.name);
            }
            if s.license.trim().is_empty() {
                bail!("{}: every source needs a license", s.name);
            }
            for f in s.downloads() {
                if f.sha256.len() != 64 || !f.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                    bail!("{}: {} needs its SHA-256 checksum", s.name, f.url);
                }
            }
            s.filters()?;
        }
        let mut names = std::collections::HashSet::new();
        for f in self.sources.iter().flat_map(Source::downloads) {
            if !names.insert(Recipe::download_path(Path::new(""), &f)) {
                bail!(
                    "two downloads would be saved as {:?}: give one a `file` name",
                    Recipe::download_path(Path::new(""), &f)
                );
            }
        }
        Ok(())
    }

    /// Where a download is kept in the sources folder: under its `file` name, or the end of its URL.
    pub fn download_path(dir: &Path, f: &File) -> PathBuf {
        if !f.file.is_empty() {
            return dir.join(&f.file);
        }
        let url = &f.url;
        let name = url.split(['?', '#']).next().unwrap_or(url).rsplit('/').find(|s| !s.is_empty()).unwrap_or("file");
        dir.join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECIPE: &str = r#"
slug = "survival"
name = "Survival"
description = "Emergency preparedness"
version = "2026-12"
license = "Public domain"

[[sources]]
name = "Ready.gov"
license = "Public domain (FEMA)"
url = "https://download.kiwix.org/zim/zimit/ready.gov_en_all_2026-10.zim"
sha256 = "0000000000000000000000000000000000000000000000000000000000000000"
link = "https://{path}"
include = ["^www\\.ready\\.gov/"]
exclude = ["/es/"]
title_strip = [" \\| Ready\\.gov$"]
"#;

    #[test]
    fn the_repos_recipes_are_valid() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/recipes");
        let mut slugs = std::collections::HashSet::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|x| x == "toml") {
                let r = Recipe::load(&path).unwrap_or_else(|e| panic!("{}: {e:#}", path.display()));
                assert!(slugs.insert(r.slug.clone()), "two recipes for {}", r.slug);
                assert_eq!(path.file_stem().unwrap().to_string_lossy(), r.slug, "a recipe is named after its slug");
            }
        }
        assert!(slugs.len() >= 6);
    }

    #[test]
    fn loads_and_checks() {
        let r: Recipe = toml::from_str(RECIPE).unwrap();
        r.check().unwrap();
        let s = &r.sources[0];
        assert!(s.is_zim());
        let f = s.filters().unwrap();
        assert!(f.keeps("www.ready.gov/plan"));
        assert!(!f.keeps("www.ready.gov/es/plan"));
        assert!(!f.keeps("other.gov/plan"));
        assert_eq!(f.title("Make a Plan | Ready.gov"), "Make a Plan");
        assert_eq!(s.link_for("www.ready.gov/a b?c").unwrap(), "https://www.ready.gov/a%20b%3Fc");
        assert_eq!(
            Recipe::download_path(Path::new("/s"), &s.downloads()[0]),
            Path::new("/s/ready.gov_en_all_2026-10.zim")
        );

        let bad = RECIPE.replace("0000000000000000000000000000000000000000000000000000000000000000", "abc");
        assert!(toml::from_str::<Recipe>(&bad).unwrap().check().is_err());
        let typo = RECIPE.replace("exclude =", "exclud =");
        assert!(toml::from_str::<Recipe>(&typo).is_err());
    }

    #[test]
    fn a_folder_is_found_next_to_the_recipe() {
        let dir = tempfile::tempdir().unwrap();
        let recipe = dir.path().join("cabin.toml");
        let toml = "slug = \"cabin\"\nname = \"Cabin\"\ndescription = \"\"\nversion = \"2026-12\"\nlicense = \"Ours\"\n\n[[sources]]\nname = \"Notes\"\nlicense = \"Ours\"\npath = \"notes\"\n";
        std::fs::write(&recipe, toml).unwrap();
        let r = Recipe::load(&recipe).unwrap();
        assert_eq!(Path::new(&r.sources[0].path), dir.path().join("notes"));
    }
}
