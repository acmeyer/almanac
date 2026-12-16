//! Building a pack from a recipe: each source's pages are cleaned into text, split into
//! passages and indexed into one pack file. Archives are read cluster by cluster on several
//! threads, so even all of Wikipedia builds in hours, not days.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use anyhow::{Context, Result, bail};

use super::html::{Cleaner, looks_english, words};
use super::recipe::{Filters, Recipe, Source};
use super::{EXTENSION, Manifest, SourceInfo};
use crate::library::extract;
use crate::library::index::{BuiltDoc, Index};
use crate::library::split;
use crate::zim::{Target, Zim};

/// Documents with fewer words than this are left out, unless a source says otherwise: pages with
/// next to no text, such as a title over an empty body. Short articles are kept.
const MIN_WORDS: usize = 5;
/// Documents are written in batches of about this many characters.
const BATCH_CHARS: usize = 16 << 20;

pub struct Options {
    /// Where downloaded sources are (see [`super::fetch`]).
    pub sources_dir: PathBuf,
    /// Where the pack file is written.
    pub out_dir: PathBuf,
    pub threads: usize,
    /// Take at most this many documents from each source: a quick trial build.
    pub limit: Option<usize>,
}

impl Options {
    pub fn new(sources_dir: PathBuf, out_dir: PathBuf) -> Options {
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).saturating_sub(1).max(1);
        Options { sources_dir, out_dir, threads, limit: None }
    }
}

#[derive(Debug, Clone)]
pub enum Progress {
    /// Starting a source, with how many pages or files it has to read.
    Source { name: String, items: usize },
    /// Pages read so far in the current source, and how many were kept.
    Read { done: usize, kept: usize },
    /// Merging the index and writing the pack file.
    Finishing,
}

pub struct Built {
    pub path: PathBuf,
    pub manifest: Manifest,
    pub failed: Vec<String>,
}

/// One document, read and cleaned.
struct Doc {
    path: String,
    title: String,
    url: Option<String>,
    text: String,
}

pub fn build(
    recipe: &Recipe,
    opts: &Options,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<Built> {
    recipe.check()?;
    std::fs::create_dir_all(&opts.out_dir)?;
    let dest = opts.out_dir.join(format!("{}.{EXTENSION}", recipe.slug));
    let building = opts.out_dir.join(format!("{}.{EXTENSION}.building", recipe.slug));
    // Declared before the writer, so the file is removed after the writer closes it, whether the
    // build finishes or fails.
    let _cleanup = RemoveOnDrop(&building);
    let mut writer =
        Writer { idx: Index::create_for_build(&building)?, batch: Vec::new(), size: 0, seen: HashSet::new() };
    let mut sources = Vec::new();
    let mut failed = Vec::new();
    let mut ids = HashSet::new();
    for src in &recipe.sources {
        let filters = src.filters()?;
        // Documents are addressed `<source>/<path>`, so each source needs its own id: names
        // like "C" and "C++" slugify alike, and the later one is numbered.
        let base = crate::library::slugify(&src.name);
        let id = (1..)
            .map(|n| if n == 1 { base.clone() } else { format!("{base}-{n}") })
            .find(|id| !ids.contains(id))
            .unwrap();
        ids.insert(id.clone());
        let mut ctx = SourceCtx { src, id, filters: &filters, kept: 0, min_words: src.min_words.unwrap_or(MIN_WORDS) };
        if src.is_zim() {
            let path = if src.path.is_empty() {
                Recipe::download_path(&opts.sources_dir, &src.downloads()[0])
            } else {
                crate::settings::expand_home(&src.path)
            };
            read_zim(&mut ctx, &path, opts, cancel, &mut writer, &mut failed, &mut progress)?;
        } else {
            read_files(&mut ctx, opts, cancel, &mut writer, &mut failed, &mut progress)?;
        }
        if cancel.load(Ordering::Relaxed) {
            bail!("stopped");
        }
        sources.push(SourceInfo {
            name: src.name.clone(),
            about: src.about.clone(),
            license: src.license.clone(),
            noncommercial: src.noncommercial,
            home: src.home.clone(),
            docs: ctx.kept as u64,
        });
    }
    writer.flush()?;
    let stats = writer.idx.stats()?;
    let manifest = Manifest {
        slug: recipe.slug.clone(),
        name: recipe.name.clone(),
        description: recipe.description.clone(),
        version: recipe.version.clone(),
        license: recipe.license.clone(),
        noncommercial: recipe.sources.iter().any(|s| s.noncommercial),
        built: chrono::Utc::now().format("%Y-%m-%d").to_string(),
        docs: stats.docs as u64,
        passages: stats.passages as u64,
        sources,
    };
    writer.idx.set_meta(super::MANIFEST_KEY, &serde_json::to_string(&manifest)?)?;
    writer.idx.set_meta("recipe", &toml::to_string(recipe)?)?;
    progress(Progress::Finishing);
    writer.idx.finish_pack(&dest, opts.threads)?;
    Ok(Built { path: dest, manifest, failed })
}

/// Removes a file when dropped: a build's working copy, which is no use once the build ends.
struct RemoveOnDrop<'a>(&'a Path);

impl Drop for RemoveOnDrop<'_> {
    fn drop(&mut self) {
        std::fs::remove_file(self.0).ok();
    }
}

struct SourceCtx<'a> {
    src: &'a Source,
    id: String,
    filters: &'a Filters,
    kept: usize,
    min_words: usize,
}

struct Writer {
    idx: Index,
    batch: Vec<BuiltDoc>,
    size: usize,
    /// Hashes of texts already in the pack: copies of a page are left out.
    seen: HashSet<u64>,
}

impl Writer {
    fn add(&mut self, ctx: &mut SourceCtx<'_>, doc: Doc) -> Result<bool> {
        if words(&doc.text) < ctx.min_words || doc.title.trim().is_empty() {
            return Ok(false);
        }
        if ctx.src.english && !looks_english(&doc.text) {
            return Ok(false);
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        doc.text.hash(&mut h);
        if !self.seen.insert(h.finish()) {
            return Ok(false);
        }
        let passages = split::split(&doc.text);
        self.size += doc.text.len();
        self.batch.push(BuiltDoc {
            path: format!("{}/{}", ctx.id, doc.path),
            title: doc.title.chars().take(300).collect(),
            url: doc.url,
            source: Some(ctx.src.name.clone()),
            license: Some(ctx.src.license.clone()),
            size: doc.text.len() as i64,
            passages,
        });
        ctx.kept += 1;
        if self.size >= BATCH_CHARS {
            self.flush()?;
        }
        Ok(true)
    }

    fn flush(&mut self) -> Result<()> {
        if !self.batch.is_empty() {
            self.idx.add_batch(&self.batch)?;
            self.batch.clear();
            self.size = 0;
        }
        Ok(())
    }
}

/// A page to read from an archive: where its content is, and its entry.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Item {
    cluster: u32,
    blob: u32,
    entry: u32,
    mime: u16,
}

fn read_zim(
    ctx: &mut SourceCtx<'_>,
    path: &Path,
    opts: &Options,
    cancel: &AtomicBool,
    writer: &mut Writer,
    failed: &mut Vec<String>,
    progress: &mut impl FnMut(Progress),
) -> Result<()> {
    let zim = Zim::open(path).with_context(|| format!("{}: run `almanac pack fetch` first", ctx.src.name))?;
    let ns = zim.content_namespace();
    let types = ctx.src.types();
    // A MindTouch site's pages keep their text apart from the pages themselves.
    let site = if super::mindtouch::is_mindtouch(&zim)? { Some(super::mindtouch::Site::read(&zim)?) } else { None };
    let front = if ctx.src.all_pages { None } else { zim.front_articles()? };
    let front = front.map(|list| {
        let mut marks = vec![false; zim.entry_count() as usize];
        for i in list {
            if let Some(m) = marks.get_mut(i as usize) {
                *m = true;
            }
        }
        marks
    });
    let mut items = Vec::new();
    for i in 0..zim.entry_count() {
        let e = zim.entry(i)?;
        let Target::Blob { mime, cluster, blob } = e.target else { continue };
        if e.namespace != ns {
            continue;
        }
        if let Some(site) = &site {
            // Its text, unless the recipe leaves the page out by path or license.
            if site
                .page_for(&e.path)
                .is_some_and(|p| !p.licensed_as(&ctx.src.exclude_licenses) && ctx.filters.keeps(&p.path))
            {
                items.push(Item { cluster, blob, entry: i, mime });
            }
            continue;
        }
        let m = zim.mime(mime);
        if !types.iter().any(|t| m.starts_with(t.as_str())) {
            continue;
        }
        if m.starts_with("text/html") && front.as_ref().is_some_and(|f| !f[i as usize]) {
            continue;
        }
        if ctx.filters.keeps(&e.path) {
            items.push(Item { cluster, blob, entry: i, mime });
        }
    }
    items.sort_unstable();
    if let Some(limit) = opts.limit {
        // A spread across the archive, not only its first clusters.
        let step = (items.len() / limit.max(1)).max(1);
        items = items.into_iter().step_by(step).take(limit).collect();
    }
    progress(Progress::Source { name: ctx.src.name.clone(), items: items.len() });
    let mut groups: Vec<Range<usize>> = Vec::new();
    for (i, it) in items.iter().enumerate() {
        match groups.last_mut() {
            Some(g) if items[g.start].cluster == it.cluster => g.end = i + 1,
            _ => groups.push(i..i + 1),
        }
    }

    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::sync_channel::<Result<Vec<Doc>, String>>(512);
    let (zim, items, groups, src, filters, site) = (&zim, &items, &groups, ctx.src, ctx.filters, site.as_ref());
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..opts.threads {
            let tx = tx.clone();
            let next = &next;
            scope.spawn(move || {
                let cleaner = match Cleaner::new(&src.drop) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = tx.send(Err(format!("{e:#}")));
                        return;
                    }
                };
                loop {
                    let g = next.fetch_add(1, Ordering::Relaxed);
                    let Some(range) = groups.get(g) else { return };
                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    let cluster = zim.cluster(items[range.start].cluster);
                    for it in &items[range.clone()] {
                        let path = || zim.entry(it.entry).map(|e| e.path).unwrap_or_default();
                        let doc = match &cluster {
                            // A page the HTML converter crashes on is reported, not the end of the build.
                            Ok(c) => match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                page(zim, c, it, src, filters, &cleaner, site)
                            })) {
                                Ok(doc) => doc.map_err(|e| format!("{}: {e:#}", path())),
                                Err(_) => Err(format!("{}: the HTML converter crashed on it", path())),
                            },
                            Err(e) => Err(format!("{e:#}")),
                        };
                        if tx.send(doc).is_err() {
                            return;
                        }
                    }
                }
            });
        }
        drop(tx);
        let (mut done, mut last) = (0, Instant::now());
        for msg in rx {
            done += 1;
            match msg {
                Ok(docs) => {
                    for doc in docs {
                        writer.add(ctx, doc)?;
                    }
                }
                Err(e) => {
                    if failed.len() < 1000 {
                        failed.push(format!("{}: {e}", src.name));
                    }
                }
            }
            if last.elapsed().as_millis() > 500 {
                progress(Progress::Read { done, kept: ctx.kept });
                last = Instant::now();
            }
        }
        progress(Progress::Read { done, kept: ctx.kept });
        Ok(())
    })?;
    Ok(())
}

/// One page of an archive, cleaned: one document, none when there's nothing to keep, or a
/// PDF's chapters when the source asks for them.
fn page(
    zim: &Zim,
    cluster: &crate::zim::Cluster,
    it: &Item,
    src: &Source,
    filters: &Filters,
    cleaner: &Cleaner,
    site: Option<&super::mindtouch::Site>,
) -> Result<Vec<Doc>> {
    let e = zim.entry(it.entry)?;
    let bytes = cluster.blob(it.blob as usize).context("a page's content is missing")?;
    if let Some(p) = site.and_then(|s| s.page_for(&e.path)) {
        let text = cleaner.text(super::mindtouch::html_body(bytes)?.as_bytes())?;
        return Ok(vec![Doc {
            url: src.link_for(&p.path),
            title: filters.title(&p.title),
            path: p.path.clone(),
            text,
        }]);
    }
    let mime = zim.mime(it.mime);
    let (title, text) = if mime.starts_with("text/html") {
        (e.title.clone(), cleaner.text(bytes)?)
    } else if mime.starts_with("text/plain") {
        (e.title.clone(), String::from_utf8_lossy(bytes).into_owned())
    } else {
        // PDFs, EPUBs and other documents go through the same readers as your own files.
        let ext = match mime {
            "application/pdf" => "pdf",
            "application/epub+zip" => "epub",
            m if m.contains("wordprocessingml") => "docx",
            _ => return Ok(Vec::new()),
        };
        let dir = tempfile::tempdir()?;
        let name: String =
            e.path.rsplit('/').next().unwrap_or_default().chars().filter(|c| !"\\:*?\"<>|".contains(*c)).collect();
        let name =
            if name.to_ascii_lowercase().ends_with(&format!(".{ext}")) { name } else { format!("document.{ext}") };
        let f = dir.path().join(&name);
        std::fs::write(&f, bytes)?;
        if src.chapters && ext == "pdf" {
            let book = src.titles.get(&e.path).cloned().unwrap_or_else(|| e.title.clone());
            return chapter_docs(&f, &e.path, &filters.title(&book), src.link_for(&e.path).as_deref(), &[]);
        }
        let x = extract::extract(&f)?;
        let stem = f.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let title = if e.title != e.path {
            e.title.clone()
        } else if x.title != stem {
            x.title
        } else {
            stem.replace(['_', '-'], " ")
        };
        (title, x.text)
    };
    let title = src.titles.get(&e.path).cloned().unwrap_or(title);
    Ok(vec![Doc { url: src.link_for(&e.path), title: filters.title(&title), path: e.path, text }])
}

/// A PDF as one document per chapter (by its outline, or by `outline` when that's given):
/// titled "Book: Chapter" (the pages before the first chapter are titled with the book's),
/// addressed `path#page=N`, and linked to its first page.
fn chapter_docs(
    file: &Path,
    path: &str,
    book: &str,
    url: Option<&str>,
    outline: &[(usize, String)],
) -> Result<Vec<Doc>> {
    let (own, chapters) = crate::library::pdf::chapters(file, outline)?;
    let stem = || {
        let name = path.rsplit('/').next().unwrap_or(path);
        name.strip_suffix(".pdf").or_else(|| name.strip_suffix(".PDF")).unwrap_or(name).replace(['_', '-'], " ")
    };
    let book = match (book.trim().is_empty() || book == path, own.is_empty()) {
        (false, _) => book.to_owned(),
        (true, false) => own,
        (true, true) => stem(),
    };
    Ok(chapters
        .into_iter()
        .map(|c| Doc {
            path: format!("{path}#page={}", c.page),
            title: if c.title.is_empty() { book.clone() } else { format!("{book}: {}", c.title) },
            url: url.map(|u| format!("{u}#page={}", c.page)),
            text: c.text,
        })
        .collect())
}

/// A file for [`read_files`] to read.
#[derive(Default)]
struct ToRead {
    path: PathBuf,
    /// Its id in the pack.
    id: String,
    /// Its title from the recipe, if any.
    title: String,
    /// Its web address.
    url: Option<String>,
    /// Its chapters from the recipe, if any.
    outline: Vec<(usize, String)>,
}

fn read_files(
    ctx: &mut SourceCtx<'_>,
    opts: &Options,
    cancel: &AtomicBool,
    writer: &mut Writer,
    failed: &mut Vec<String>,
    progress: &mut impl FnMut(Progress),
) -> Result<()> {
    let mut files: Vec<ToRead> = Vec::new();
    if !ctx.src.path.is_empty() {
        let root = crate::settings::expand_home(&ctx.src.path);
        if !root.exists() {
            bail!("{}: there's nothing at {}", ctx.src.name, root.display());
        }
        if root.is_dir() {
            for entry in ignore::WalkBuilder::new(&root).hidden(true).build().flatten() {
                let p = entry.path();
                if entry.file_type().is_some_and(|t| t.is_file()) && extract::kind(p).is_some() {
                    let rel = p.strip_prefix(&root).unwrap_or(p).to_string_lossy().replace('\\', "/");
                    if ctx.filters.keeps(&rel) {
                        let url = ctx.src.link_for(&rel);
                        files.push(ToRead { path: p.to_owned(), id: rel, url, ..Default::default() });
                    }
                }
            }
            files.sort_by(|a, b| a.path.cmp(&b.path));
        } else {
            let name = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            files.push(ToRead { path: root.clone(), id: name, ..Default::default() });
        }
    }
    for f in ctx.src.downloads() {
        let p = Recipe::download_path(&opts.sources_dir, &f);
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let link = if f.link.is_empty() { &f.url } else { &f.link };
        files.push(ToRead {
            path: p,
            id: name,
            title: f.title.clone(),
            url: Some(link.clone()),
            outline: f.outline.clone(),
        });
    }
    if let Some(limit) = opts.limit {
        files.truncate(limit);
    }
    progress(Progress::Source { name: ctx.src.name.clone(), items: files.len() });
    let cleaner = Cleaner::new(&ctx.src.drop)?;
    for (done, ToRead { path, id, title, url, outline }) in files.into_iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !path.exists() {
            bail!("{} isn't downloaded yet: run `almanac pack fetch` first", path.display());
        }
        if ctx.src.chapters && extract::kind(&path) == Some(extract::Kind::Pdf) {
            match chapter_docs(&path, &id, &title, url.as_deref(), &outline) {
                Ok(docs) => {
                    for doc in docs {
                        writer.add(ctx, doc)?;
                    }
                }
                Err(e) => failed.push(format!("{}: {}: {e:#}", ctx.src.name, path.display())),
            }
            progress(Progress::Read { done: done + 1, kept: ctx.kept });
            continue;
        }
        let read = match extract::kind(&path) {
            Some(extract::Kind::Html) => std::fs::read(&path)
                .map_err(anyhow::Error::from)
                .and_then(|b| Ok(extract::Extracted { title: String::new(), text: cleaner.text(&b)? }))
                .map(|mut x| {
                    x.title = extract::extract(&path).map(|e| e.title).unwrap_or_default();
                    x
                }),
            Some(_) => extract::extract(&path),
            None => Err(anyhow::anyhow!("not a file type Almanac can read")),
        };
        match read {
            Ok(x) => {
                let title = if title.is_empty() { ctx.filters.title(&x.title) } else { title };
                writer.add(ctx, Doc { path: id, title, url, text: x.text })?;
            }
            Err(e) => failed.push(format!("{}: {}: {e:#}", ctx.src.name, path.display())),
        }
        progress(Progress::Read { done: done + 1, kept: ctx.kept });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::Libraries;
    use crate::zim::write::{Item, archive, meta, page};

    #[test]
    fn builds_a_pack_from_an_archive_and_files() {
        let dir = tempfile::tempdir().unwrap();
        let zim = dir.path().join("w.zim");
        let long =
            |s: &str| format!("<h1>{s}</h1><p>{}</p>", format!("{s} is described here in some detail. ").repeat(10));
        let (water, fire, stub, user) = (long("Water"), long("Fire"), "<p>Too short.</p>", long("User Bob"));
        let listing = Item {
            namespace: 'X',
            path: "listing/titleOrdered/v1",
            title: "",
            mime: "application/octet-stream+zimlisting",
            content: b"",
            redirect: None,
        };
        archive(
            &zim,
            &[
                page("Water", "Water", &water),
                page("Water_copy", "Water (copy)", &water),
                page("Fire", "Fire", &fire),
                page("Stub", "Stub", stub),
                page("users/bob", "User Bob", &user),
                page("Hidden", "Hidden", &long("Hidden")),
                meta("Title", "Test"),
                listing,
            ],
            true,
            &["Fire", "Stub", "Water", "Water_copy", "users/bob"],
        );
        let notes = dir.path().join("notes");
        std::fs::create_dir(&notes).unwrap();
        std::fs::write(
            notes.join("knots.md"),
            format!("# Knots\n\n{}", "Tie a bowline to make a fixed loop. ".repeat(10)),
        )
        .unwrap();
        let recipe: Recipe = toml::from_str(&format!(
            r#"
slug = "test"
name = "Test pack"
description = "For tests"
version = "2026-12"
license = "CC BY-SA 4.0"

[[sources]]
name = "Wiki"
license = "CC BY-SA 4.0"
path = "{}"
link = "https://example.org/wiki/{{path}}"
exclude = ["^users/"]

[[sources]]
name = "Notes"
license = "Public domain"
noncommercial = true
path = "{}"
"#,
            zim.display().to_string().replace('\\', "/"),
            notes.display().to_string().replace('\\', "/")
        ))
        .unwrap();
        let out = dir.path().join("out");
        let opts = Options::new(dir.path().join("sources"), out.clone());
        let built = build(&recipe, &opts, &AtomicBool::new(false), |_| {}).unwrap();
        assert!(built.failed.is_empty(), "{:?}", built.failed);
        assert_eq!(built.path, out.join("test.almanac"));
        assert!(!out.join("test.almanac.building").exists());
        // Water (its copy is dropped), Fire and the note; not the stub, the user page or the
        // page the archive doesn't list as an article.
        assert_eq!(built.manifest.docs, 3);
        assert_eq!(built.manifest.sources[0].docs, 2);
        assert!(built.manifest.noncommercial);

        let m = super::super::read_manifest(&built.path).unwrap();
        assert_eq!((m.name.as_str(), m.docs), ("Test pack", 3));

        // Installed, it's searched like any library, with each document's link and license.
        let home = tempfile::tempdir().unwrap();
        let ws = crate::Workspace::open(home.path()).unwrap();
        std::fs::copy(&built.path, ws.packs_dir().join("test.almanac")).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let hits = libs.search("water described", None, 5).unwrap();
        assert_eq!(hits[0].title, "Water");
        assert_eq!(hits[0].location, "https://example.org/wiki/Water");
        let p = libs.read(&hits[0].id, 2000).unwrap().unwrap();
        assert_eq!(p.license.as_deref(), Some("CC BY-SA 4.0"));
        assert_eq!(libs.search("bowline", None, 5).unwrap()[0].title, "Knots");
        assert!(libs.search("hidden", Some("test"), 5).unwrap().is_empty());
        let lib = crate::library::find(&ws, "test").unwrap();
        assert_eq!(lib.name, "Test pack");
    }

    #[test]
    fn splits_pdfs_into_chapters() {
        if !crate::library::pdf::available() {
            eprintln!("PDFium isn't installed (engine/fetch-pdfium.sh): skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let books = dir.path().join("books");
        std::fs::create_dir_all(&books).unwrap();
        let pdf = crate::library::pdf::test_pdf(
            "Field Guide, by the Survival Society",
            &[
                ("Chapter 1 Water", "Boil water for one minute before drinking it."),
                ("Chapter 2 Fire", "Gather dry tinder and kindling before lighting a fire."),
            ],
        );
        std::fs::write(books.join("field-guide.pdf"), pdf).unwrap();
        // And a PDF in an archive, titled by the recipe.
        let pocket = crate::library::pdf::test_pdf("Pocket Guide", &[("Knots", "Tie a bowline for a fixed loop.")]);
        let zim = dir.path().join("guides.zim");
        archive(
            &zim,
            &[
                Item {
                    namespace: 'C',
                    path: "files/pocket.pdf",
                    title: "files/pocket.pdf",
                    mime: "application/pdf",
                    content: &pocket,
                    redirect: None,
                },
                meta("Title", "Guides"),
            ],
            true,
            &["files/pocket.pdf"],
        );
        let recipe: Recipe = toml::from_str(&format!(
            r#"
slug = "test"
name = "Test pack"
description = "For tests"
version = "2026-12"
license = "Public domain"

[[sources]]
name = "Guides"
license = "Public domain"
path = "{}"
link = "https://example.org/{{path}}"
chapters = true

[[sources]]
name = "Archive"
license = "Public domain"
path = "{}"
link = "https://example.org/{{path}}"
types = ["application/pdf"]
chapters = true

[sources.titles]
"files/pocket.pdf" = "Pocket Guide"
"#,
            books.display().to_string().replace('\\', "/"),
            zim.display().to_string().replace('\\', "/")
        ))
        .unwrap();
        let out = dir.path().join("out");
        let built =
            build(&recipe, &Options::new(dir.path().join("sources"), out), &AtomicBool::new(false), |_| {}).unwrap();
        assert!(built.failed.is_empty(), "{:?}", built.failed);
        // Each book's chapters and the field guide's cover; the pocket guide's two-word cover
        // is too short to keep.
        assert_eq!(built.manifest.docs, 4);

        let home = tempfile::tempdir().unwrap();
        let ws = crate::Workspace::open(home.path()).unwrap();
        std::fs::copy(&built.path, ws.packs_dir().join("test.almanac")).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let hit = &libs.search("bowline loop", None, 5).unwrap()[0];
        assert_eq!(hit.title, "Pocket Guide: Knots");
        assert_eq!(hit.location, "https://example.org/files/pocket.pdf#page=2");
        // This PDF has no title of its own, so the book is named for its file.
        let hit = &libs.search("tinder kindling", None, 5).unwrap()[0];
        assert_eq!(hit.title, "field guide: Chapter 2 Fire");
        assert_eq!(hit.location, "https://example.org/field-guide.pdf#page=3");
        assert_eq!(libs.search("survival society", None, 5).unwrap()[0].title, "field guide");
    }

    #[test]
    fn sources_whose_names_slugify_alike_keep_their_own_documents() {
        let dir = tempfile::tempdir().unwrap();
        let mut sources = String::new();
        for (name, text) in [
            ("C", "Pointers hold the address of a value in memory."),
            ("C++", "Templates let one function work with many types."),
        ] {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("intro.txt"), text).unwrap();
            sources += &format!(
                "[[sources]]\nname = \"{name}\"\nlicense = \"Public domain\"\npath = \"{}\"\n\n",
                folder.display().to_string().replace('\\', "/")
            );
        }
        let recipe: Recipe = toml::from_str(&format!(
            "slug = \"test\"\nname = \"Test pack\"\ndescription = \"For tests\"\nversion = \"2026-12\"\nlicense = \"Public domain\"\n\n{sources}"
        ))
        .unwrap();
        let opts = Options::new(dir.path().join("sources"), dir.path().join("out"));
        let built = build(&recipe, &opts, &AtomicBool::new(false), |_| {}).unwrap();
        assert_eq!(built.manifest.docs, 2);
        let paths: Vec<String> = rusqlite::Connection::open(&built.path)
            .unwrap()
            .prepare("SELECT path FROM docs ORDER BY path")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(paths, ["c-2/intro.txt", "c/intro.txt"]);
    }

    #[test]
    fn reads_mindtouch_archives_and_can_leave_out_pages_by_license() {
        let dir = tempfile::tempdir().unwrap();
        let shell = |title: &str, address: &str| {
            format!(
                "<html><head><title>{title}</title><meta http-equiv=\"refresh\" content=\"0;URL='../index.html#/{address}'\" /></head><body></body></html>"
            )
        };
        let body = |html: &str| serde_json::json!({ "htmlBody": html }).to_string();
        let licensing = r##"<h2>By Page</h2><ul>
<li><a href="#/Bookshelves/Book/01:_Water" target="_blank">1.1: Water</a>  -
  <a href="https://creativecommons.org/licenses/by/4.0/" target="_blank"><em>CC BY 4.0</em></a></li>
<li><a target="_blank" href="#/Bookshelves/Book/02%3A_Ice" rel="internal">1.2: Ice</a> &mdash; <a target="_blank" href="https://www.ck12info.org/curriculum-materials-license">
  <em>CK-12 License</em></a></li>
</ul>"##;
        let pages = [
            (
                "1",
                "1.1: Water",
                "Bookshelves/Book/01%3A_Water",
                "<p>Water boils at one hundred degrees Celsius at sea level.</p>",
            ),
            (
                "2",
                "1.2: Ice",
                "Bookshelves/Book/02:_Ice",
                "<p>Ice floats because it is less dense than liquid water.</p>",
            ),
            (
                "4",
                "1.3: Today's Rain",
                "Bookshelves/Book/03:_Today's_Rain",
                "<p>Rain falls when droplets in clouds grow too heavy.</p>",
            ),
            ("3", "Detailed Licensing", "Bookshelves/Book/zz:_Back_Matter/Detailed_Licensing", licensing),
        ];
        let shells: Vec<(String, String, String, String)> = pages
            .iter()
            .map(|(id, title, address, html)| {
                (format!("index/page_{id}"), title.to_string(), shell(title, address), body(html))
            })
            .collect();
        let contents: Vec<String> = pages.iter().map(|(id, ..)| format!("content/page_content_{id}.json")).collect();
        let mut items = vec![meta("Title", "Science LibreTexts"), meta("Scraper", "mindtouch2zim v0.1.1")];
        for ((path, title, html, json), content) in shells.iter().zip(&contents) {
            items.push(page(path, title, html));
            items.push(Item {
                namespace: 'C',
                path: content,
                title: content,
                mime: "application/json",
                content: json.as_bytes(),
                redirect: None,
            });
        }
        let zim = dir.path().join("science.zim");
        let front: Vec<&str> = shells.iter().map(|s| s.0.as_str()).collect();
        archive(&zim, &items, true, &front);
        let build_with = |more: &str, out: &str| {
            let recipe: Recipe = toml::from_str(&format!(
                r#"
slug = "test"
name = "Test pack"
description = "For tests"
version = "2026-12"
license = "Open licenses"

[[sources]]
name = "Science"
license = "As each page says"
path = "{}"
link = "https://science.libretexts.org/{{path}}"
exclude = ["/Detailed_Licensing$"]
{more}
"#,
                zim.display().to_string().replace('\\', "/")
            ))
            .unwrap();
            let built = build(
                &recipe,
                &Options::new(dir.path().join("sources"), dir.path().join(out)),
                &AtomicBool::new(false),
                |_| {},
            )
            .unwrap();
            assert!(built.failed.is_empty(), "{:?}", built.failed);
            built
        };
        // Every page but the licensing page, which the recipe leaves out.
        assert_eq!(build_with("", "all").manifest.docs, 3);
        // Water and rain: Ice is under the CK-12 License.
        let built = build_with(r#"exclude_licenses = ["ck-12"]"#, "out");
        assert_eq!(built.manifest.docs, 2);

        let home = tempfile::tempdir().unwrap();
        let ws = crate::Workspace::open(home.path()).unwrap();
        std::fs::copy(&built.path, ws.packs_dir().join("test.almanac")).unwrap();
        let libs = Libraries::open(&ws, None).unwrap();
        let hit = &libs.search("water boils", None, 5).unwrap()[0];
        assert_eq!(hit.title, "1.1: Water");
        assert_eq!(hit.location, "https://science.libretexts.org/Bookshelves/Book/01:_Water");
        let hit = &libs.search("droplets clouds", None, 5).unwrap()[0];
        assert_eq!(hit.location, "https://science.libretexts.org/Bookshelves/Book/03:_Today's_Rain");
    }

    #[test]
    fn a_failed_build_leaves_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let recipe: Recipe = toml::from_str(&format!(
            r#"
slug = "test"
name = "Test pack"
description = "For tests"
version = "2026-12"
license = "CC BY-SA 4.0"

[[sources]]
name = "Wiki"
license = "CC BY-SA 4.0"
path = "{}"
"#,
            dir.path().join("missing.zim").display().to_string().replace('\\', "/")
        ))
        .unwrap();
        let out = dir.path().join("out");
        let opts = Options::new(dir.path().join("sources"), out.clone());
        assert!(build(&recipe, &opts, &AtomicBool::new(false), |_| {}).is_err());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    }
}
