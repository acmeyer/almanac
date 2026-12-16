//! One library's index: a SQLite database of documents and their passages, with an FTS5
//! keyword index (BM25 ranking, see [`super::rank`]) over passage titles, headings and text.
//!
//! In a pack, passage text is stored compressed: each passage on its own, with zstd and a
//! dictionary trained on the pack's own passages (table `dict`). Text is most of a pack, and
//! this makes it about 2.5 times smaller while any passage still reads on its own. A passage
//! stored as TEXT is plain; one stored as a BLOB is compressed.

use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::types::{Type, ValueRef};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};

use super::rank;
use super::split::Passage;

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE IF NOT EXISTS docs(
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,      -- file path, or an id within a pack
    title TEXT NOT NULL,
    url TEXT,                       -- where a pack's document came from
    source TEXT,                    -- the collection within a pack it came from
    license TEXT,
    mtime INTEGER NOT NULL DEFAULT 0,
    size INTEGER NOT NULL DEFAULT 0,
    hash TEXT,
    indexed_at INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS passages(
    id INTEGER PRIMARY KEY,
    doc_id INTEGER NOT NULL REFERENCES docs(id) ON DELETE CASCADE,
    ord INTEGER NOT NULL,
    heading TEXT NOT NULL DEFAULT '',
    text TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS passages_doc ON passages(doc_id, ord);
CREATE VIRTUAL TABLE IF NOT EXISTS fts USING fts5(
    title, heading, text,
    content='', contentless_delete=1,
    tokenize='porter unicode61 remove_diacritics 2'
);
"#;

/// zstd level for a pack's passages: well past this, packs get barely smaller and builds slower.
const PACK_LEVEL: i32 = 9;
/// Passages sampled to train a pack's dictionary, and the dictionary's size.
const DICT_SAMPLES: i64 = 20_000;
const DICT_SIZE: usize = 112 * 1024;

pub struct Index {
    db: Connection,
    /// Decompresses passage text, in a pack that has it compressed.
    unpack: Option<RefCell<zstd::bulk::Decompressor<'static>>>,
    /// The ranking functions, added when the index is first searched.
    ranks: OnceCell<rank::Shared>,
}

#[derive(Debug, Clone)]
pub struct DocRow {
    pub id: i64,
    pub path: String,
    pub title: String,
    pub mtime: i64,
    pub size: i64,
}

#[derive(Debug, Clone)]
pub struct RawHit {
    pub passage_id: i64,
    pub doc_id: i64,
    pub title: String,
    pub heading: String,
    pub path: String,
    pub url: Option<String>,
    pub source: Option<String>,
    pub text: String,
    /// BM25: lower is better. Comparable only with other hits from the same index.
    pub score: f64,
    /// Whether the passage was found with every query word (rather than with some of them).
    pub all_words: bool,
    /// The passage's length in words, and each query word's count in it, weighted by column:
    /// with [`Found::stats`], what its score is made of.
    pub length: f64,
    pub freqs: Vec<f64>,
}

/// A search's results, and the statistics their scores were worked out with, so that results
/// from several indexes can be scored again on one scale.
#[derive(Debug, Default)]
pub struct Found {
    pub hits: Vec<RawHit>,
    pub stats: rank::Stats,
}

/// A document's text, as passages, for reading it in full.
#[derive(Debug, Clone)]
pub struct DocText {
    pub title: String,
    pub path: String,
    pub url: Option<String>,
    pub source: Option<String>,
    pub license: Option<String>,
    pub passages: Vec<DocPassage>,
    /// The document goes on before the first passage, or after the last.
    pub more_before: bool,
    pub more_after: bool,
}

#[derive(Debug, Clone)]
pub struct DocPassage {
    pub id: i64,
    pub heading: String,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct Read {
    pub title: String,
    pub path: String,
    pub url: Option<String>,
    pub source: Option<String>,
    pub license: Option<String>,
    pub text: String,
    /// The passages read, in order.
    pub ids: Vec<i64>,
    pub next_id: Option<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub docs: i64,
    pub passages: i64,
}

impl Index {
    pub fn create_or_open(path: &Path) -> Result<Index> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let db = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")?;
        db.execute_batch(SCHEMA)?;
        db.execute("INSERT OR IGNORE INTO meta(key, value) VALUES('schema', ?1)", [SCHEMA_VERSION.to_string()])?;
        Ok(Index { db, unpack: None, ranks: OnceCell::new() })
    }

    /// Creates an index to build a pack in: fast to write, not safe against crashes (a failed
    /// build is started again). Finish it with [`Index::finish_pack`].
    pub fn create_for_build(path: &Path) -> Result<Index> {
        if path.exists() {
            std::fs::remove_file(path)?;
        }
        let db = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        db.execute_batch(
            "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-524288;",
        )?;
        db.execute_batch(SCHEMA)?;
        db.execute("INSERT OR IGNORE INTO meta(key, value) VALUES('schema', ?1)", [SCHEMA_VERSION.to_string()])?;
        Ok(Index { db, unpack: None, ranks: OnceCell::new() })
    }

    /// Adds documents to an index being built, in one transaction.
    pub fn add_batch(&mut self, docs: &[BuiltDoc]) -> Result<()> {
        let tx = self.db.transaction()?;
        {
            let mut doc_ins = tx.prepare_cached(
                "INSERT INTO docs(path, title, url, source, license, mtime, size, hash, indexed_at)
                 VALUES(?1, ?2, ?3, ?4, ?5, 0, ?6, NULL, strftime('%s','now'))",
            )?;
            let mut ins =
                tx.prepare_cached("INSERT INTO passages(doc_id, ord, heading, text) VALUES(?1, ?2, ?3, ?4)")?;
            let mut fts = tx.prepare_cached("INSERT INTO fts(rowid, title, heading, text) VALUES(?1, ?2, ?3, ?4)")?;
            for d in docs {
                doc_ins.execute(params![d.path, d.title, d.url, d.source, d.license, d.size])?;
                let doc_id = tx.last_insert_rowid();
                for (ord, p) in d.passages.iter().enumerate() {
                    ins.execute(params![doc_id, ord as i64, p.heading, p.text])?;
                    let pid = tx.last_insert_rowid();
                    fts.execute(params![pid, d.title, p.heading, p.text])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Finishes a pack: compresses its passages, merges the keyword index into one piece and
    /// writes a compact copy to `dest`, a single file that opens read-only anywhere.
    pub fn finish_pack(self, dest: &Path, threads: usize) -> Result<()> {
        self.compress_passages(threads)?;
        self.db.execute_batch("INSERT INTO fts(fts) VALUES('optimize'); ANALYZE;")?;
        if dest.exists() {
            std::fs::remove_file(dest)?;
        }
        self.db.execute("VACUUM INTO ?1", [dest.to_string_lossy()])?;
        Ok(())
    }

    /// Compresses every passage's text with a dictionary trained on a sample of them, and
    /// stores the dictionary. Leaves the text as it is when there's too little to train on.
    fn compress_passages(&self, threads: usize) -> Result<()> {
        let count: i64 = self.db.query_row("SELECT COUNT(*) FROM passages", [], |r| r.get(0))?;
        let step = (count / DICT_SAMPLES).max(1);
        let samples: Vec<Vec<u8>> = self
            .db
            .prepare("SELECT CAST(text AS BLOB) FROM passages WHERE id % ?1 = 0 LIMIT ?2")?
            .query_map(params![step, DICT_SAMPLES], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let Ok(dict) = zstd::dict::from_samples(&samples, DICT_SIZE) else { return Ok(()) };
        drop(samples);
        self.db.execute_batch("CREATE TABLE dict(id INTEGER PRIMARY KEY, data BLOB NOT NULL)")?;
        self.db.execute("INSERT INTO dict(id, data) VALUES(1, ?1)", [&dict])?;
        let prepared = zstd::dict::EncoderDictionary::copy(&dict, PACK_LEVEL);
        let threads = threads.max(1);
        let mut last = 0i64;
        loop {
            let rows: Vec<(i64, String)> = self
                .db
                .prepare_cached("SELECT id, text FROM passages WHERE id > ?1 ORDER BY id LIMIT 100000")?
                .query_map([last], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let Some(&(end, _)) = rows.last() else { break };
            last = end;
            let packed: Vec<Vec<(i64, Vec<u8>)>> = std::thread::scope(|s| {
                let jobs: Vec<_> = rows
                    .chunks(rows.len().div_ceil(threads))
                    .map(|part| {
                        let prepared = &prepared;
                        s.spawn(move || -> std::io::Result<Vec<(i64, Vec<u8>)>> {
                            let mut z = zstd::bulk::Compressor::with_prepared_dictionary(prepared)?;
                            part.iter().map(|(id, text)| Ok((*id, z.compress(text.as_bytes())?))).collect()
                        })
                    })
                    .collect();
                jobs.into_iter().map(|j| j.join().expect("compressing passages")).collect::<std::io::Result<_>>()
            })?;
            let tx = self.db.unchecked_transaction()?;
            {
                let mut up = tx.prepare_cached("UPDATE passages SET text = ?2 WHERE id = ?1")?;
                for (id, blob) in packed.iter().flatten() {
                    up.execute(params![id, blob])?;
                }
            }
            tx.commit()?;
        }
        Ok(())
    }

    /// Opens an index read-only (packs; a library on a read-only drive).
    pub fn open_read_only(path: &Path) -> Result<Index> {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let mut db = Connection::open_with_flags(path, flags).with_context(|| format!("opening {}", path.display()))?;
        if db.query_row("SELECT COUNT(*) FROM meta", [], |_| Ok(())).is_err() {
            // A WAL database on a read-only disk can't be opened normally.
            let uri = format!("file:{}?immutable=1", path.display());
            db = Connection::open_with_flags(uri, flags)?;
        }
        let has_dict: bool =
            db.query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'dict'", [], |r| {
                r.get::<_, i64>(0).map(|n| n > 0)
            })?;
        let unpack = if has_dict {
            let dict: Vec<u8> = db.query_row("SELECT data FROM dict WHERE id = 1", [], |r| r.get(0))?;
            Some(RefCell::new(zstd::bulk::Decompressor::with_dictionary(&dict)?))
        } else {
            None
        };
        Ok(Index { db, unpack, ranks: OnceCell::new() })
    }

    /// A passage's text, as stored: plain, or compressed (see the module docs).
    fn passage_text(&self, v: ValueRef<'_>, col: usize) -> rusqlite::Result<String> {
        let bad =
            |e: Box<dyn std::error::Error + Send + Sync>| rusqlite::Error::FromSqlConversionFailure(col, Type::Blob, e);
        match v {
            ValueRef::Text(t) => Ok(String::from_utf8_lossy(t).into_owned()),
            ValueRef::Blob(b) => {
                let Some(unpack) = &self.unpack else { return Err(bad("compressed text without a dictionary".into())) };
                let size = zstd::zstd_safe::get_frame_content_size(b).ok().flatten().unwrap_or(0) as usize;
                let bytes = unpack.borrow_mut().decompress(b, size).map_err(|e| bad(e.into()))?;
                String::from_utf8(bytes).map_err(|e| bad(e.into()))
            }
            other => Err(rusqlite::Error::InvalidColumnType(col, "text".into(), other.data_type())),
        }
    }

    pub fn stats(&self) -> Result<Stats> {
        Ok(Stats {
            docs: self.db.query_row("SELECT COUNT(*) FROM docs", [], |r| r.get(0))?,
            passages: self.db.query_row("SELECT COUNT(*) FROM passages", [], |r| r.get(0))?,
        })
    }

    pub fn doc_by_path(&self, path: &str) -> Result<Option<DocRow>> {
        Ok(self
            .db
            .query_row("SELECT id, path, title, mtime, size FROM docs WHERE path = ?1", [path], |r| {
                Ok(DocRow { id: r.get(0)?, path: r.get(1)?, title: r.get(2)?, mtime: r.get(3)?, size: r.get(4)? })
            })
            .optional()?)
    }

    pub fn doc_paths(&self) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare("SELECT path FROM docs")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a document, or replaces it and its passages if one with this path exists.
    pub fn put_doc(&mut self, doc: &NewDoc<'_>, passages: &[Passage]) -> Result<i64> {
        let tx = self.db.transaction()?;
        let old: Option<i64> =
            tx.query_row("SELECT id FROM docs WHERE path = ?1", [doc.path], |r| r.get(0)).optional()?;
        if let Some(id) = old {
            delete_doc_tx(&tx, id)?;
        }
        tx.execute(
            "INSERT INTO docs(path, title, url, source, license, mtime, size, hash, indexed_at)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, strftime('%s','now'))",
            params![doc.path, doc.title, doc.url, doc.source, doc.license, doc.mtime, doc.size, doc.hash],
        )?;
        let doc_id = tx.last_insert_rowid();
        {
            let mut ins = tx.prepare("INSERT INTO passages(doc_id, ord, heading, text) VALUES(?1, ?2, ?3, ?4)")?;
            let mut fts = tx.prepare("INSERT INTO fts(rowid, title, heading, text) VALUES(?1, ?2, ?3, ?4)")?;
            for (ord, p) in passages.iter().enumerate() {
                ins.execute(params![doc_id, ord as i64, p.heading, p.text])?;
                let pid = tx.last_insert_rowid();
                fts.execute(params![pid, doc.title, p.heading, p.text])?;
            }
        }
        tx.commit()?;
        Ok(doc_id)
    }

    pub fn delete_doc_by_path(&mut self, path: &str) -> Result<bool> {
        let tx = self.db.transaction()?;
        let id: Option<i64> = tx.query_row("SELECT id FROM docs WHERE path = ?1", [path], |r| r.get(0)).optional()?;
        if let Some(id) = id {
            delete_doc_tx(&tx, id)?;
        }
        tx.commit()?;
        Ok(id.is_some())
    }

    /// The best passages for a keyword query, at most one per document. Tries every word first,
    /// then any word when that finds too little.
    pub fn search(&self, words: &[String], limit: usize) -> Result<Found> {
        if words.is_empty() {
            return Ok(Found::default());
        }
        let shared = self.ranks()?;
        *shared.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let terms: Vec<String> = words.iter().map(|w| format!("\"{}\"", w.replace('"', ""))).collect();
        let find = |query: &str| -> Result<Vec<(i64, f64)>> {
            let mut stmt = self.db.prepare_cached(
                "SELECT rowid, almanac_rank(fts) AS score FROM fts WHERE fts MATCH ?1 ORDER BY score LIMIT 300",
            )?;
            Ok(stmt.query_map([query], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
        };
        let mut query = terms.join(" ");
        let mut hits = find(&query)?;
        let every: HashSet<i64> = hits.iter().map(|(pid, _)| *pid).collect();
        if hits.len() < 3 && words.len() > 1 {
            query = terms.join(" OR ");
            hits = find(&query)?;
        }
        let (rows, tokens) = rank::totals(&self.db)?;
        // Counted by almanac_rank as the query ran; nothing ran when nothing matched.
        let counts = shared.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_else(|| vec![0; words.len()]);
        let mut out = Vec::new();
        let mut seen_docs = HashSet::new();
        let mut stmt = self.db.prepare_cached(
            "SELECT p.doc_id, d.title, p.heading, d.path, d.url, d.source, p.text
             FROM passages p JOIN docs d ON d.id = p.doc_id WHERE p.id = ?1",
        )?;
        let mut describe =
            self.db.prepare_cached("SELECT almanac_row(fts) FROM fts WHERE fts MATCH ?1 AND rowid = ?2")?;
        for (pid, score) in hits {
            let row = stmt
                .query_row([pid], |r| {
                    Ok(RawHit {
                        passage_id: pid,
                        doc_id: r.get(0)?,
                        title: r.get(1)?,
                        heading: r.get(2)?,
                        path: r.get(3)?,
                        url: r.get(4)?,
                        source: r.get(5)?,
                        text: self.passage_text(r.get_ref(6)?, 6)?,
                        score,
                        all_words: every.contains(&pid),
                        length: 0.0,
                        freqs: Vec::new(),
                    })
                })
                .optional()?;
            let Some(mut hit) = row else { continue };
            if !seen_docs.insert(hit.doc_id) {
                continue;
            }
            let described: String = describe.query_row(params![query, pid], |r| r.get(0))?;
            (hit.length, hit.freqs) = rank::parse_row(&described);
            out.push(hit);
            if out.len() >= limit {
                break;
            }
        }
        Ok(Found { hits: out, stats: rank::Stats { rows, tokens, hits: counts } })
    }

    fn ranks(&self) -> Result<&rank::Shared> {
        if self.ranks.get().is_none() {
            let shared = rank::register(&self.db)?;
            let _ = self.ranks.set(shared);
        }
        Ok(self.ranks.get().expect("set above"))
    }

    /// A document's text starting at a passage, about `max_chars` long.
    pub fn read(&self, passage_id: i64, max_chars: usize) -> Result<Option<Read>> {
        let head = self
            .db
            .query_row(
                "SELECT p.doc_id, p.ord, d.title, d.path, d.url, d.source, d.license
                 FROM passages p JOIN docs d ON d.id = p.doc_id WHERE p.id = ?1",
                [passage_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((doc_id, ord, title, path, url, source, license)) = head else { return Ok(None) };
        let mut stmt =
            self.db.prepare_cached("SELECT id, text FROM passages WHERE doc_id = ?1 AND ord >= ?2 ORDER BY ord")?;
        let mut rows = stmt.query(params![doc_id, ord])?;
        let mut parts = Vec::new();
        let mut ids = Vec::new();
        let mut size = 0;
        let mut next_id = None;
        while let Some(r) = rows.next()? {
            let (id, text): (i64, String) = (r.get(0)?, self.passage_text(r.get_ref(1)?, 1)?);
            if !parts.is_empty() && size + text.len() > max_chars {
                next_id = Some(id);
                break;
            }
            size += text.len();
            parts.push(text);
            ids.push(id);
        }
        Ok(Some(Read { title, path, url, source, license, text: parts.join("\n\n"), ids, next_id }))
    }

    /// A document's passages around one, `around` before and after it at most, in order.
    pub fn document(&self, passage_id: i64, around: i64) -> Result<Option<DocText>> {
        let head = self
            .db
            .query_row(
                "SELECT p.doc_id, p.ord, d.title, d.path, d.url, d.source, d.license
                 FROM passages p JOIN docs d ON d.id = p.doc_id WHERE p.id = ?1",
                [passage_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((doc_id, ord, title, path, url, source, license)) = head else { return Ok(None) };
        let (first, last): (i64, i64) =
            self.db.query_row("SELECT MIN(ord), MAX(ord) FROM passages WHERE doc_id = ?1", [doc_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let mut stmt = self.db.prepare_cached(
            "SELECT id, heading, text FROM passages WHERE doc_id = ?1 AND ord BETWEEN ?2 AND ?3 ORDER BY ord",
        )?;
        let mut rows = stmt.query(params![doc_id, ord - around, ord + around])?;
        let mut passages = Vec::new();
        while let Some(r) = rows.next()? {
            passages.push(DocPassage { id: r.get(0)?, heading: r.get(1)?, text: self.passage_text(r.get_ref(2)?, 2)? });
        }
        Ok(Some(DocText {
            title,
            path,
            url,
            source,
            license,
            passages,
            more_before: ord - around > first,
            more_after: ord + around < last,
        }))
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO meta(key, value) VALUES(?1, ?2)", [key, value])?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    /// Compacts the database after large changes.
    pub fn optimize(&self) -> Result<()> {
        self.db.execute_batch("INSERT INTO fts(fts) VALUES('optimize'); PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
}

fn delete_doc_tx(tx: &rusqlite::Transaction<'_>, doc_id: i64) -> Result<()> {
    tx.execute("DELETE FROM fts WHERE rowid IN (SELECT id FROM passages WHERE doc_id = ?1)", [doc_id])?;
    tx.execute("DELETE FROM passages WHERE doc_id = ?1", [doc_id])?;
    tx.execute("DELETE FROM docs WHERE id = ?1", [doc_id])?;
    Ok(())
}

/// A document for [`Index::add_batch`].
#[derive(Debug, Clone)]
pub struct BuiltDoc {
    pub path: String,
    pub title: String,
    pub url: Option<String>,
    pub source: Option<String>,
    pub license: Option<String>,
    pub size: i64,
    pub passages: Vec<Passage>,
}

pub struct NewDoc<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub url: Option<&'a str>,
    pub source: Option<&'a str>,
    pub license: Option<&'a str>,
    pub mtime: i64,
    pub size: i64,
    pub hash: Option<&'a str>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::split::split;

    fn doc<'a>(path: &'a str, title: &'a str) -> NewDoc<'a> {
        NewDoc { path, title, url: None, source: None, license: None, mtime: 1, size: 1, hash: None }
    }

    #[test]
    fn indexes_searches_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let mut idx = Index::create_or_open(&dir.path().join("index.sqlite")).unwrap();
        let generator = format!(
            "# Generator safety\n\nNever run a generator indoors. Carbon monoxide kills.\n\n{}",
            "More text. ".repeat(300)
        );
        idx.put_doc(&doc("/a/generator.md", "Generator safety"), &split(&generator)).unwrap();
        idx.put_doc(&doc("/a/water.md", "Water"), &split("# Water\n\nBoiling water makes it safe to drink.")).unwrap();

        let w = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let hits = idx.search(&w("generators indoors"), 5).unwrap().hits; // porter stemming: generators -> generator
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Generator safety");
        // "boiling" and "garage" don't both appear anywhere: falls back to any word.
        let hits = idx.search(&w("boiling garage"), 5).unwrap().hits;
        assert_eq!(hits[0].title, "Water");

        let read = idx.read(hits[0].passage_id, 5000).unwrap().unwrap();
        assert!(read.text.contains("Boiling water"));

        let first = idx.search(&w("generator"), 5).unwrap().hits[0].passage_id;
        let r = idx.read(first, 1600).unwrap().unwrap();
        assert!(r.next_id.is_some());

        // Replacing a document replaces its passages in the index.
        idx.put_doc(&doc("/a/water.md", "Water"), &split("# Water\n\nFiltering is another way.")).unwrap();
        assert!(idx.search(&w("boiling"), 5).unwrap().hits.is_empty());
        assert_eq!(idx.search(&w("filtering"), 5).unwrap().hits.len(), 1);
        assert!(idx.delete_doc_by_path("/a/water.md").unwrap());
        assert!(idx.search(&w("filtering"), 5).unwrap().hits.is_empty());
        assert_eq!(idx.stats().unwrap().docs, 1);
    }

    #[test]
    fn packs_store_text_compressed_and_read_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut idx = Index::create_for_build(&dir.path().join("pack.building")).unwrap();
        let topics = ["water", "fire", "shelter", "first aid", "radio", "food", "generator", "map"];
        let docs: Vec<BuiltDoc> = (0..3000)
            .map(|i| {
                let topic = topics[i % topics.len()];
                let text = format!(
                    "# {topic} {i}\n\nHow to handle {topic} safely, note {i}. Keep {topic} supplies dry and \
                     check them every {} months. Number {i} of the series on {topic}.",
                    i % 12 + 1
                );
                BuiltDoc {
                    path: format!("doc/{i}"),
                    title: format!("{topic} {i}"),
                    url: None,
                    source: Some("test".into()),
                    license: None,
                    size: text.len() as i64,
                    passages: split(&text),
                }
            })
            .collect();
        idx.add_batch(&docs).unwrap();
        let dest = dir.path().join("pack.almanac");
        idx.finish_pack(&dest, 3).unwrap();

        let pack = Index::open_read_only(&dest).unwrap();
        assert!(pack.unpack.is_some());
        let blobs: i64 =
            pack.db.query_row("SELECT COUNT(*) FROM passages WHERE typeof(text) = 'blob'", [], |r| r.get(0)).unwrap();
        assert_eq!(blobs, pack.stats().unwrap().passages);
        let w = |s: &str| s.split(' ').map(str::to_owned).collect::<Vec<_>>();
        let hits = pack.search(&w("generator 2022"), 3).unwrap().hits;
        assert_eq!(hits[0].title, "generator 2022");
        assert!(hits[0].text.contains("Keep generator supplies dry"), "{}", hits[0].text);
        let read = pack.read(hits[0].passage_id, 5000).unwrap().unwrap();
        assert!(read.text.contains("Number 2022 of the series on generator"));
    }
}
