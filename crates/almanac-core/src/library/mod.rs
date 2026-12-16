//! Libraries: searchable collections of documents.
//!
//! - **Your files**: `libraries/<slug>/` holds `library.toml` (name, description, the folders it
//!   follows), `index.sqlite`, and `files/` for files added to it directly.
//! - **Packs**: `packs/<slug>.almanac`, one prebuilt, read-only index with its manifest inside
//!   (see [`crate::pack`]).
//! - **The workspace**: Almanac's own notes and artifacts, indexed in `.almanac/workspace.sqlite`.

pub mod extract;
pub mod index;
pub mod pdf;
pub mod rank;
pub mod split;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::fsutil;
use crate::workspace::Workspace;
use index::{Index, NewDoc};

pub const WORKSPACE_SLUG: &str = "workspace";
/// Files larger than this are skipped when indexing.
const MAX_FILE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Files,
    Pack,
    Workspace,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LibraryConfig {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub folders: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LibraryInfo {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub kind: Kind,
    pub dir: PathBuf,
    /// Folders whose files are indexed.
    pub folders: Vec<PathBuf>,
    pub index_path: PathBuf,
}

impl LibraryInfo {
    /// Where files added to the library directly are kept.
    pub fn files_dir(&self) -> PathBuf {
        self.dir.join("files")
    }

    fn roots(&self) -> Vec<PathBuf> {
        let mut roots = self.folders.clone();
        if self.kind == Kind::Files {
            roots.push(self.files_dir());
        }
        roots
    }
}

/// A library name turned into a short id: lowercase letters, digits and dashes.
pub fn slugify(name: &str) -> String {
    let mut s = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
    }
    let s = s.trim_end_matches('-').chars().take(40).collect::<String>();
    if s.is_empty() { "library".into() } else { s }
}

pub fn workspace_library(ws: &Workspace) -> LibraryInfo {
    LibraryInfo {
        slug: WORKSPACE_SLUG.into(),
        name: "Almanac's notes and artifacts".into(),
        description: "Notes and files Almanac wrote in earlier chats".into(),
        kind: Kind::Workspace,
        dir: ws.state_dir(),
        folders: vec![ws.notes_dir(), ws.artifacts_dir()],
        index_path: ws.state_dir().join("workspace.sqlite"),
    }
}

/// Every library: the workspace's own, then yours, then installed packs.
pub fn list(ws: &Workspace) -> Result<Vec<LibraryInfo>> {
    let mut out = vec![workspace_library(ws)];
    let mut mine = Vec::new();
    if let Ok(entries) = std::fs::read_dir(ws.libraries_dir()) {
        for entry in entries.flatten() {
            let dir = entry.path();
            let cfg_path = dir.join("library.toml");
            let Ok(text) = std::fs::read_to_string(&cfg_path) else { continue };
            let cfg: LibraryConfig =
                toml::from_str(&text).with_context(|| format!("{} has a mistake in it", cfg_path.display()))?;
            let slug = entry.file_name().to_string_lossy().to_string();
            mine.push(LibraryInfo {
                name: if cfg.name.is_empty() { slug.clone() } else { cfg.name },
                slug,
                description: cfg.description,
                kind: Kind::Files,
                folders: cfg.folders.iter().map(|f| crate::settings::expand_home(f)).collect(),
                index_path: dir.join("index.sqlite"),
                dir,
            });
        }
    }
    mine.sort_by(|a, b| a.slug.cmp(&b.slug));
    out.extend(mine);
    let mut packs = Vec::new();
    for file in crate::pack::files_in(&ws.packs_dir()) {
        let Ok(m) = crate::pack::read_manifest(&file) else { continue };
        let stem = file.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let slug = if m.slug.is_empty() { stem } else { m.slug };
        if packs.iter().any(|p: &LibraryInfo| p.slug == slug) {
            continue;
        }
        packs.push(LibraryInfo {
            name: if m.name.is_empty() { slug.clone() } else { m.name },
            slug,
            description: m.description,
            kind: Kind::Pack,
            folders: Vec::new(),
            dir: ws.packs_dir(),
            index_path: file,
        });
    }
    packs.sort_by(|a, b| a.slug.cmp(&b.slug));
    out.extend(packs);
    Ok(out)
}

pub fn find(ws: &Workspace, slug_or_name: &str) -> Result<LibraryInfo> {
    let want = slug_or_name.to_lowercase();
    list(ws)?
        .into_iter()
        .find(|l| l.slug == want || l.name.to_lowercase() == want || l.slug == slugify(&want))
        .with_context(|| format!("No library called {slug_or_name:?}. Run `almanac library list` to see them."))
}

/// Creates a library of your files, following `folders` (which may be empty: add files later).
pub fn create(ws: &Workspace, name: &str, description: &str, folders: &[PathBuf]) -> Result<LibraryInfo> {
    let slug = slugify(name);
    if slug == WORKSPACE_SLUG || list(ws)?.iter().any(|l| l.slug == slug) {
        bail!("There's already a library called {name:?}.");
    }
    let dir = ws.libraries_dir().join(&slug);
    let mut cfg =
        LibraryConfig { name: name.trim().to_owned(), description: description.trim().to_owned(), folders: vec![] };
    for f in folders {
        let real = dunce::canonicalize(f).with_context(|| format!("{} doesn't exist", f.display()))?;
        if !real.is_dir() {
            bail!("{} isn't a folder", f.display());
        }
        cfg.folders.push(real.to_string_lossy().to_string());
    }
    std::fs::create_dir_all(dir.join("files"))?;
    fsutil::write_atomic(&dir.join("library.toml"), toml::to_string_pretty(&cfg)?.as_bytes())?;
    find(ws, &slug)
}

pub fn add_folder(ws: &Workspace, lib: &LibraryInfo, folder: &Path) -> Result<LibraryInfo> {
    if lib.kind != Kind::Files {
        bail!("Only your own libraries can follow folders.");
    }
    let real = dunce::canonicalize(folder).with_context(|| format!("{} doesn't exist", folder.display()))?;
    if !real.is_dir() {
        bail!("{} isn't a folder", folder.display());
    }
    let path = lib.dir.join("library.toml");
    let mut cfg: LibraryConfig = toml::from_str(&std::fs::read_to_string(&path)?)?;
    let real = real.to_string_lossy().to_string();
    if !cfg.folders.contains(&real) {
        cfg.folders.push(real);
    }
    fsutil::write_atomic(&path, toml::to_string_pretty(&cfg)?.as_bytes())?;
    find(ws, &lib.slug)
}

/// Copies files into a library (its `files/` folder). Returns where they went.
pub fn import_files(lib: &LibraryInfo, files: &[PathBuf]) -> Result<Vec<PathBuf>> {
    if lib.kind != Kind::Files {
        bail!("Files can only be added to your own libraries.");
    }
    let dest = lib.files_dir();
    std::fs::create_dir_all(&dest)?;
    let mut out = Vec::new();
    for f in files {
        if f.is_dir() {
            bail!("{} is a folder: add folders with `almanac library add-folder`.", f.display());
        }
        if extract::kind(f).is_none() {
            bail!("{} isn't a file type Almanac can read.", f.display());
        }
        let name = f.file_name().context("no file name")?;
        let mut target = dest.join(name);
        let mut n = 2;
        while target.exists() {
            let stem = f.file_stem().unwrap_or_default().to_string_lossy();
            let ext = f.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
            target = dest.join(format!("{stem} ({n}){ext}"));
            n += 1;
        }
        std::fs::copy(f, &target).with_context(|| format!("copying {}", f.display()))?;
        out.push(target);
    }
    Ok(out)
}

/// Deletes a library of your files: its index and the files added to it. Followed folders are untouched.
/// A pack is uninstalled: its file is deleted.
pub fn remove(lib: &LibraryInfo) -> Result<()> {
    match lib.kind {
        Kind::Workspace => bail!("Almanac's own notes library can't be removed."),
        Kind::Files => std::fs::remove_dir_all(&lib.dir)?,
        // A pack used where it is (linked) loses only the link.
        Kind::Pack => std::fs::remove_file(&lib.index_path)?,
    }
    Ok(())
}

#[derive(Debug, Default, Clone)]
pub struct SyncReport {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
    pub unchanged: usize,
    pub failed: Vec<(PathBuf, String)>,
}

#[derive(Debug, Clone)]
pub enum SyncProgress {
    Reading(PathBuf),
    Failed(PathBuf, String),
}

/// Brings a library's index up to date with its folders: new and changed files are read,
/// removed ones are dropped.
pub fn sync(lib: &LibraryInfo, mut progress: impl FnMut(SyncProgress)) -> Result<SyncReport> {
    if lib.kind == Kind::Pack {
        bail!("Packs come ready-made and can't be reindexed.");
    }
    let mut idx = Index::create_or_open(&lib.index_path)?;
    let mut report = SyncReport::default();
    let mut seen = HashSet::new();
    for root in lib.roots() {
        if !root.exists() {
            continue;
        }
        let walker = ignore::WalkBuilder::new(&root).hidden(true).git_ignore(true).follow_links(false).build();
        for entry in walker.flatten() {
            if !entry.file_type().is_some_and(|t| t.is_file()) || extract::kind(entry.path()).is_none() {
                continue;
            }
            let path = entry.path().to_path_buf();
            let key = path.to_string_lossy().to_string();
            seen.insert(key.clone());
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > MAX_FILE_BYTES {
                continue;
            }
            let mtime =
                meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
            let size = meta.len() as i64;
            let existing = idx.doc_by_path(&key)?;
            if existing.as_ref().is_some_and(|d| d.mtime == mtime && d.size == size) {
                report.unchanged += 1;
                continue;
            }
            progress(SyncProgress::Reading(path.clone()));
            match extract::extract(&path) {
                Ok(doc) => {
                    let passages = split::split(&doc.text);
                    idx.put_doc(
                        &NewDoc {
                            path: &key,
                            title: &doc.title,
                            url: None,
                            source: None,
                            license: None,
                            mtime,
                            size,
                            hash: None,
                        },
                        &passages,
                    )?;
                    if existing.is_some() { report.updated += 1 } else { report.added += 1 }
                }
                Err(e) => {
                    let why = format!("{e:#}");
                    progress(SyncProgress::Failed(path.clone(), why.clone()));
                    report.failed.push((path, why));
                    // A file that can no longer be read shouldn't keep its old text in the index.
                    if existing.is_some() {
                        idx.delete_doc_by_path(&key)?;
                    }
                }
            }
        }
    }
    for path in idx.doc_paths()? {
        if !seen.contains(&path) {
            idx.delete_doc_by_path(&path)?;
            report.removed += 1;
        }
    }
    if report.added + report.updated + report.removed > 50 {
        idx.optimize()?;
    }
    Ok(report)
}

/// The libraries open for a chat, searched together. Safe to share between threads: each
/// index is used by one at a time.
pub struct Libraries {
    entries: Vec<(LibraryInfo, std::sync::Mutex<Index>)>,
}

fn locked(idx: &std::sync::Mutex<Index>) -> std::sync::MutexGuard<'_, Index> {
    // A panic elsewhere doesn't leave an index half-changed: searches only read.
    idx.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    /// `<library>:<passage>`, for read_passage.
    pub id: String,
    pub library: String,
    pub title: String,
    pub heading: String,
    pub snippet: String,
    /// A file path, or a pack document's URL.
    pub location: String,
    /// Higher is better; comparable across the libraries of one search.
    #[serde(skip)]
    pub score: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Passage {
    pub id: String,
    pub library: String,
    pub title: String,
    pub location: String,
    pub license: Option<String>,
    pub text: String,
    /// The passages read (`<library>:<passage>`), in order: `id` and those after it.
    pub ids: Vec<String>,
    pub next_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub kind: Kind,
    pub docs: i64,
}

impl Libraries {
    /// Opens libraries for searching: all of them, or those named in `only`. The workspace's own
    /// library is brought up to date first (it is small).
    pub fn open(ws: &Workspace, only: Option<&[String]>) -> Result<Libraries> {
        let mut entries = Vec::new();
        for lib in list(ws)? {
            if let Some(only) = only
                && !only.iter().any(|o| o == &lib.slug || o.eq_ignore_ascii_case(&lib.name))
            {
                continue;
            }
            if lib.kind == Kind::Workspace {
                sync(&lib, |_| {})?;
            }
            if !lib.index_path.exists() {
                continue;
            }
            let idx = match lib.kind {
                Kind::Pack => Index::open_read_only(&lib.index_path)?,
                _ => Index::create_or_open(&lib.index_path)?,
            };
            entries.push((lib, std::sync::Mutex::new(idx)));
        }
        Ok(Libraries { entries })
    }

    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|(_, idx)| locked(idx).stats().map(|s| s.docs == 0).unwrap_or(true))
    }

    pub fn summaries(&self) -> Vec<Summary> {
        self.entries
            .iter()
            .map(|(l, idx)| Summary {
                slug: l.slug.clone(),
                name: l.name.clone(),
                description: l.description.clone(),
                kind: l.kind,
                docs: locked(idx).stats().map(|s| s.docs).unwrap_or(0),
            })
            .collect()
    }

    /// Searches every open library (or one), best results first, one per document.
    ///
    /// Each library finds its best candidates by its own BM25 scores, which can't be compared
    /// with another library's: they rest on the library's own word statistics, so a word common
    /// in one (`president` in Wikipedia) scores low there and high where it's rare. So every
    /// candidate is scored again with the statistics of all the libraries searched, as if they
    /// were one ([`rank`]). A title made only of the query's words, and at least half of them
    /// ("Speed of light" for "speed of light", "Salary" for "salary etymology", but not
    /// "Tornado" for "what to do in a tornado"), counts extra: it's what the query names.
    /// Results that match every word of the query come before those that match only some.
    pub fn search(&self, query: &str, library: Option<&str>, limit: usize) -> Result<Vec<Hit>> {
        let words = query_words(query);
        let mut stats = rank::Stats::default();
        let mut found = Vec::new();
        for (lib, idx) in &self.entries {
            if let Some(want) = library.filter(|w| !w.is_empty() && *w != "any" && *w != "all")
                && want != lib.slug
                && !want.eq_ignore_ascii_case(&lib.name)
            {
                continue;
            }
            // Well past `limit`: the library's own order isn't the merged one, and a title that
            // names the query may be far down it (a long dictionary entry among short ones).
            let f = locked(idx).search(&words, limit * 8)?;
            stats.add(&f.stats);
            found.push((lib, f.hits));
        }
        let mut hits = Vec::new();
        for (lib, raw) in found {
            for h in raw {
                let score = stats.score(h.length, &h.freqs) * (1.0 + title_share(&h.title, query));
                hits.push((
                    !h.all_words,
                    Hit {
                        id: format!("{}:{}", lib.slug, h.passage_id),
                        library: lib.name.clone(),
                        snippet: snippet(&h.text, &words, 360),
                        location: h.url.clone().unwrap_or(h.path.clone()),
                        title: h.title,
                        heading: h.heading,
                        score,
                    },
                ));
            }
        }
        hits.sort_by(|(a, x), (b, y)| {
            a.cmp(b).then(y.score.partial_cmp(&x.score).unwrap_or(std::cmp::Ordering::Equal))
        });
        Ok(hits.into_iter().take(limit).map(|(_, h)| h).collect())
    }

    /// Reads from a passage id (`<library>:<passage>`) on, about `max_chars` of text.
    pub fn read(&self, id: &str, max_chars: usize) -> Result<Option<Passage>> {
        let Some((slug, n)) = id.trim().rsplit_once(':') else { return Ok(None) };
        let Ok(n) = n.trim().parse::<i64>() else { return Ok(None) };
        let Some((lib, idx)) = self.entries.iter().find(|(l, _)| l.slug == slug.trim()) else { return Ok(None) };
        let read = locked(idx).read(n, max_chars)?;
        Ok(read.map(|r| Passage {
            id: format!("{}:{n}", lib.slug),
            library: lib.name.clone(),
            location: r.url.clone().unwrap_or(r.path.clone()),
            title: r.title,
            license: r.license,
            text: r.text,
            ids: r.ids.iter().map(|n| format!("{}:{n}", lib.slug)).collect(),
            next_id: r.next_id.map(|n| format!("{}:{n}", lib.slug)),
        }))
    }

    /// One passage's text.
    pub fn passage_text(&self, id: &str) -> Result<Option<String>> {
        Ok(self.read(id, 1)?.map(|p| p.text))
    }
}

impl Libraries {
    /// The document a passage (`<library>:<passage>`) is in, for reading it in full: its passages
    /// around that one (`around` before and after it at most). See [`Document::find_page`].
    pub fn document(&self, id: &str, around: i64) -> Result<Option<Document>> {
        let Some((slug, n)) = id.trim().rsplit_once(':') else { return Ok(None) };
        let Ok(n) = n.trim().parse::<i64>() else { return Ok(None) };
        let Some((lib, idx)) = self.entries.iter().find(|(l, _)| l.slug == slug.trim()) else { return Ok(None) };
        let Some(doc) = locked(idx).document(n, around)? else { return Ok(None) };
        // Pack documents have an id within the pack for a path; one's own files have a real path.
        let file = (lib.kind != Kind::Pack).then(|| PathBuf::from(&doc.path)).filter(|p| p.is_file());
        Ok(Some(Document {
            id: format!("{}:{n}", lib.slug),
            library: lib.name.clone(),
            pack: lib.kind == Kind::Pack,
            title: doc.title,
            url: doc.url,
            file,
            source: doc.source,
            license: doc.license,
            page: None,
            passages: doc
                .passages
                .into_iter()
                .map(|q| DocPassage { id: format!("{}:{}", lib.slug, q.id), heading: q.heading, text: q.text })
                .collect(),
            more_before: doc.more_before,
            more_after: doc.more_after,
        }))
    }
}

/// A document from a library, for reading in full: see [`Libraries::document`].
#[derive(Debug, Clone, Serialize)]
pub struct Document {
    /// The passage it was opened at.
    pub id: String,
    pub library: String,
    pub pack: bool,
    pub title: String,
    /// Where a pack's document came from.
    pub url: Option<String>,
    /// One's own file.
    pub file: Option<PathBuf>,
    /// The collection within a pack it came from.
    pub source: Option<String>,
    pub license: Option<String>,
    /// For a PDF, the page the passage starts on, from 1.
    pub page: Option<usize>,
    pub passages: Vec<DocPassage>,
    /// The document goes on before the first passage, or after the last.
    pub more_before: bool,
    pub more_after: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DocPassage {
    pub id: String,
    pub heading: String,
    pub text: String,
}

impl Document {
    /// For a PDF of one's own, finds the page the passage it was opened at starts on (reading the
    /// whole PDF, so only when it's shown).
    pub fn find_page(&mut self) {
        let Some(file) = self.file.as_deref() else { return };
        if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
            return;
        }
        if let Some(p) = self.passages.iter().find(|p| p.id == self.id) {
            self.page = pdf::page_of(file, &p.text).ok().flatten();
        }
    }
}

const STOPWORDS: &[&str] = &[
    "a",
    "about",
    "above",
    "after",
    "again",
    "against",
    "all",
    "am",
    "an",
    "and",
    "any",
    "are",
    "as",
    "at",
    "be",
    "because",
    "been",
    "before",
    "being",
    "below",
    "between",
    "both",
    "but",
    "by",
    "can",
    "could",
    "did",
    "do",
    "does",
    "doing",
    "down",
    "during",
    "each",
    "few",
    "for",
    "from",
    "further",
    "had",
    "has",
    "have",
    "having",
    "he",
    "her",
    "here",
    "hers",
    "herself",
    "him",
    "himself",
    "his",
    "how",
    "i",
    "if",
    "in",
    "into",
    "is",
    "it",
    "its",
    "itself",
    "just",
    "me",
    "more",
    "most",
    "my",
    "myself",
    "no",
    "nor",
    "not",
    "now",
    "of",
    "off",
    "on",
    "once",
    "only",
    "or",
    "other",
    "our",
    "ours",
    "ourselves",
    "out",
    "over",
    "own",
    "same",
    "she",
    "should",
    "so",
    "some",
    "such",
    "than",
    "that",
    "the",
    "their",
    "theirs",
    "them",
    "themselves",
    "then",
    "there",
    "these",
    "they",
    "this",
    "those",
    "through",
    "to",
    "too",
    "under",
    "until",
    "up",
    "very",
    "was",
    "we",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "whom",
    "why",
    "will",
    "with",
    "would",
    "you",
    "your",
    "yours",
    "yourself",
    "yourselves",
];

/// The words of a query worth searching for.
pub fn query_words(query: &str) -> Vec<String> {
    let mut out = words(query);
    out.truncate(12);
    out
}

/// The words of a text that a search uses: lowercase, without stop words or repeats.
fn words(text: &str) -> Vec<String> {
    let mut out = all_words(text);
    out.retain(|w| !STOPWORDS.contains(&w.as_str()));
    out
}

/// A text's words, lowercase, without repeats.
fn all_words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in text.to_lowercase().split(|c: char| !(c.is_alphanumeric() || c == '\'')) {
        let w = w.trim_matches('\'');
        if w.chars().count() > 1 && !out.iter().any(|o| o == w) {
            out.push(w.to_owned());
        }
    }
    out
}

/// The share of the query's words a title has, if the title is made only of query words and
/// has at least half of them; otherwise 0. Stop words count, so a question ("what to do in a
/// tornado") isn't taken for the one word it's about. Words are compared as written, not
/// stemmed, so "serendipities" isn't "serendipity".
fn title_share(title: &str, query: &str) -> f64 {
    let (t, q) = (all_words(title), all_words(query));
    if t.is_empty() || !t.iter().all(|w| q.contains(w)) {
        return 0.0;
    }
    let share = t.len() as f64 / q.len() as f64;
    if share >= 0.5 { share } else { 0.0 }
}

/// A word's first `max` bytes or fewer, ending at a character boundary ("日本" is 6 bytes).
fn prefix(word: &str, max: usize) -> &str {
    let mut end = word.len().min(max);
    while !word.is_char_boundary(end) {
        end -= 1;
    }
    &word[..end]
}

/// A short excerpt around the first query word found.
fn snippet(text: &str, words: &[String], width: usize) -> String {
    let flat: String =
        text.lines().map(|l| l.trim_start_matches('#').trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let first = words.iter().filter_map(|w| lower.find(prefix(w, 5))).min().unwrap_or(0);
    // `lower` can differ in length from `flat` for a few characters; clamp to a boundary in `flat`.
    let mut start = first.saturating_sub(80).min(flat.len());
    while !flat.is_char_boundary(start) {
        start -= 1;
    }
    let out: String = flat[start..].chars().take(width).collect();
    let more = flat[start..].chars().count() > width;
    format!("{}{}{}", if start > 0 { "..." } else { "" }, out, if more { "..." } else { "" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_and_query_words() {
        assert_eq!(slugify("My Manuals!"), "my-manuals");
        assert_eq!(slugify("  "), "library");
        assert_eq!(query_words("How do I run a generator in the garage?"), vec!["run", "generator", "garage"]);
    }

    #[test]
    fn libraries_end_to_end() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        let docs = tempfile::tempdir().unwrap();
        std::fs::write(docs.path().join("generator.md"), "# Generator\n\nKeep the generator 20 feet from the house.")
            .unwrap();
        std::fs::write(docs.path().join("skip.bin"), [0u8, 1, 2]).unwrap();
        let lib = create(&ws, "Manuals", "Equipment manuals", &[docs.path().to_path_buf()]).unwrap();
        let r = sync(&lib, |_| {}).unwrap();
        assert_eq!((r.added, r.failed.len()), (1, 0));
        std::fs::write(ws.notes_dir().join("plan.md"), "# Plan\n\nMeet at the library if the generator fails.")
            .unwrap();

        let libs = Libraries::open(&ws, None).unwrap();
        let hits = libs.search("generator", None, 5).unwrap();
        assert_eq!(hits.len(), 2);
        let manual = hits.iter().find(|h| h.library == "Manuals").unwrap();
        assert!(manual.id.starts_with("manuals:"));
        let p = libs.read(&manual.id, 5000).unwrap().unwrap();
        assert!(p.text.contains("20 feet"));
        // Which passages it read, starting with the one asked for, each readable on its own.
        assert_eq!(p.ids.first(), Some(&manual.id));
        let first = libs.passage_text(&manual.id).unwrap().unwrap();
        assert!(p.text.starts_with(&first) && first.len() <= p.text.len());
        assert!(libs.read("nope:1", 100).unwrap().is_none());
        assert_eq!(libs.search("generator", Some("workspace"), 5).unwrap().len(), 1);

        // The whole document, to read the passage in: one's own file, at its path.
        let d = libs.document(&manual.id, 50).unwrap().unwrap();
        assert_eq!((d.title.as_str(), d.library.as_str(), d.pack), ("Generator", "Manuals", false));
        let file = std::fs::canonicalize(docs.path().join("generator.md")).unwrap();
        assert_eq!(d.file.map(|f| std::fs::canonicalize(f).unwrap()), Some(file));
        assert!(d.passages.iter().any(|p| p.id == manual.id && p.text.contains("20 feet")));
        assert!(!d.more_before && !d.more_after && d.page.is_none());
        assert!(libs.document("nope:1", 50).unwrap().is_none());

        // Changes and deletions are picked up.
        std::fs::remove_file(docs.path().join("generator.md")).unwrap();
        let r = sync(&lib, |_| {}).unwrap();
        assert_eq!(r.removed, 1);
    }

    #[test]
    fn results_from_several_libraries_are_scored_on_one_scale() {
        let home = tempfile::tempdir().unwrap();
        let ws = Workspace::open(home.path()).unwrap();
        // An encyclopedia, where "president" is common, with one article that's about it.
        let enc = tempfile::tempdir().unwrap();
        std::fs::write(
            enc.path().join("head-of-state.md"),
            "# Head of state\n\nThe president leads the country. The president is elected. A president serves four \
             years. The president lives in a palace.",
        )
        .unwrap();
        for i in 0..39 {
            let text = if i < 14 { "A town whose mayor once met the president on a visit." } else { "A river town." };
            std::fs::write(enc.path().join(format!("town-{i}.md")), format!("# Town {i}\n\n{text}")).unwrap();
        }
        // Recipes, where it's rare, with one long page that mentions it once.
        let rec = tempfile::tempdir().unwrap();
        let long = "Mix the flour, sugar, butter and eggs, then bake until golden and let it cool. ".repeat(6);
        std::fs::write(rec.path().join("cake.md"), format!("# Cake\n\n{long} A president once liked it.")).unwrap();
        for i in 0..19 {
            std::fs::write(rec.path().join(format!("soup-{i}.md")), format!("# Soup {i}\n\nSimmer the beans."))
                .unwrap();
        }
        for (name, dir) in [("Encyclopedia", &enc), ("Recipes", &rec)] {
            let lib = create(&ws, name, name, &[dir.path().to_path_buf()]).unwrap();
            sync(&lib, |_| {}).unwrap();
        }
        let libs = Libraries::open(&ws, None).unwrap();

        // Each library on its own scale: the recipe's passing mention outscores the article,
        // because the word is rarer among recipes.
        let best = |slug: &str| {
            let (_, idx) = libs.entries.iter().find(|(l, _)| l.slug == slug).unwrap();
            locked(idx).search(&["president".to_owned()], 1).unwrap().hits[0].score
        };
        assert!(best("recipes") < best("encyclopedia"), "lower is better");
        // On one scale, the article comes first, and the passing mention after the towns' (merged
        // by rank, it came first: each library's best before any second best).
        let hits = libs.search("president", None, 5).unwrap();
        assert!(hits[0].location.ends_with("head-of-state.md"), "{:?}", hits[0]);
        assert!(hits.iter().all(|h| !h.location.ends_with("cake.md")));
    }

    #[test]
    fn titles_that_name_the_query_count_extra() {
        assert_eq!(title_share("Speed of light", "speed of light"), 1.0);
        assert_eq!(title_share("Salary", "salary etymology"), 0.5);
        assert_eq!(title_share("President of the United States", "first president of the United States"), 5.0 / 6.0);
        // A question isn't the one word it's about, and plurals aren't the word.
        assert_eq!(title_share("Tornado", "what to do in a tornado"), 0.0);
        assert_eq!(title_share("serendipities", "serendipity"), 0.0);
        assert_eq!(title_share("Light", "speed of light"), 0.0);
    }

    #[test]
    fn snippet_handles_unicode() {
        let s = snippet("İstanbul — çay and generator notes", &["generator".into()], 20);
        assert!(s.contains("generator") || s.contains("..."));
        // Words whose fifth byte falls inside a character: Japanese, Greek, Russian.
        let s = snippet("Notes. 日本語のテキスト, νερό and вода", &["日本語".into(), "νερό".into(), "вода".into()], 12);
        assert!(s.contains("日本"), "{s}");
        assert_eq!(prefix("日本語", 5), "日");
        assert_eq!(prefix("νερό", 5), "νε");
        assert_eq!(prefix("water", 5), "water");
    }
}
