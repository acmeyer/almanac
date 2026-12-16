//! BM25 scores that compare across libraries.
//!
//! Each index ranks its own matches with FTS5's BM25, whose word statistics (how many passages
//! hold each word, and how long passages are on average) are the index's own. A word common in
//! one library (`president` in Wikipedia) scores low there and high in a library where it's
//! rare, so two libraries' scores can't be compared. To merge results from several libraries,
//! each one reports the statistics behind its scores, and every candidate is scored again with
//! the statistics of all of them together: the same formula, as if the libraries were one.
//!
//! Two FTS5 functions do this, registered on an index's connection when it's first searched:
//!
//! - `almanac_rank(fts)` scores a row exactly as `bm25(fts, 4.0, 2.0, 1.0)` does, for the
//!   library's own order, and leaves behind how many passages hold each query word (which it
//!   counts anyway, once per query).
//! - `almanac_row(fts)` gives a row's length and, for each query word, how often it occurs in
//!   the row, weighted by column.

use std::ffi::{c_int, c_void};
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use rusqlite::Connection;
use rusqlite::ffi;

/// Weights for (title, heading, text): a match in a title counts most.
pub const WEIGHTS: [f64; 3] = [4.0, 2.0, 1.0];
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// How many passages held each query word, as `almanac_rank` last counted them.
pub type Shared = Arc<Mutex<Option<Vec<i64>>>>;

/// The statistics behind BM25 scores, for one library or several together.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    /// Passages.
    pub rows: i64,
    /// Words in all of them.
    pub tokens: i64,
    /// How many passages hold each query word.
    pub hits: Vec<i64>,
}

impl Stats {
    pub fn add(&mut self, other: &Stats) {
        self.rows += other.rows;
        self.tokens += other.tokens;
        if self.hits.len() < other.hits.len() {
            self.hits.resize(other.hits.len(), 0);
        }
        for (a, b) in self.hits.iter_mut().zip(&other.hits) {
            *a += b;
        }
    }

    /// A row's BM25 score (higher is better), from its length in words and each query word's
    /// weighted count in it.
    pub fn score(&self, length: f64, freqs: &[f64]) -> f64 {
        let avgdl = self.tokens as f64 / self.rows.max(1) as f64;
        freqs
            .iter()
            .zip(&self.hits)
            .map(|(&f, &n)| idf(self.rows, n) * (f * (K1 + 1.0)) / (f + K1 * (1.0 - B + B * length / avgdl)))
            .sum()
    }
}

/// FTS5's IDF: a word in more than half the passages counts almost nothing, but not less.
fn idf(rows: i64, hits: i64) -> f64 {
    let idf = ((rows - hits) as f64 + 0.5).ln() - (hits as f64 + 0.5).ln();
    if idf <= 0.0 { 1e-6 } else { idf }
}

/// A row as `almanac_row` describes it: its length, and each query word's weighted count.
pub fn parse_row(text: &str) -> (f64, Vec<f64>) {
    let mut it = text.split(' ').filter_map(|s| s.parse::<f64>().ok());
    let length = it.next().unwrap_or(0.0);
    (length, it.collect())
}

/// Registers the functions on a connection; the result is where `almanac_rank` leaves its
/// counts.
pub fn register(db: &Connection) -> Result<Shared> {
    let shared: Shared = Arc::new(Mutex::new(None));
    // SAFETY: the API pointer comes from SQLite and lives as long as the connection. The user
    // data is an Arc that the destructor gives back when the connection drops the function.
    unsafe {
        let api = fts5_api(db)?;
        let create = (*api).xCreateFunction.ok_or_else(|| anyhow::anyhow!("FTS5 can't add functions"))?;
        let user = Arc::into_raw(shared.clone()) as *mut c_void;
        if create(api, c"almanac_rank".as_ptr(), user, Some(rank_function), Some(drop_shared)) != ffi::SQLITE_OK {
            bail!("couldn't add almanac_rank to FTS5");
        }
        if create(api, c"almanac_row".as_ptr(), std::ptr::null_mut(), Some(row_function), None) != ffi::SQLITE_OK {
            bail!("couldn't add almanac_row to FTS5");
        }
    }
    Ok(shared)
}

/// The connection's FTS5 API, as SQLite hands it out: `SELECT fts5(?)` with a pointer bound.
unsafe fn fts5_api(db: &Connection) -> Result<*mut ffi::fts5_api> {
    let mut api: *mut ffi::fts5_api = std::ptr::null_mut();
    unsafe {
        let mut stmt: *mut ffi::sqlite3_stmt = std::ptr::null_mut();
        if ffi::sqlite3_prepare_v2(db.handle(), c"SELECT fts5(?1)".as_ptr(), -1, &mut stmt, std::ptr::null_mut())
            != ffi::SQLITE_OK
        {
            bail!("this SQLite has no FTS5");
        }
        ffi::sqlite3_bind_pointer(stmt, 1, (&raw mut api).cast(), c"fts5_api_ptr".as_ptr(), None);
        ffi::sqlite3_step(stmt);
        ffi::sqlite3_finalize(stmt);
    }
    if api.is_null() {
        bail!("this SQLite has no FTS5 API");
    }
    Ok(api)
}

unsafe extern "C" fn drop_shared(p: *mut c_void) {
    // SAFETY: `p` is the Arc that `register` gave SQLite.
    drop(unsafe { Arc::from_raw(p as *const Mutex<Option<Vec<i64>>>) });
}

/// What `almanac_rank` works out once per query.
struct Query {
    idf: Vec<f64>,
    avgdl: f64,
}

unsafe extern "C" fn drop_query(p: *mut c_void) {
    // SAFETY: `p` is the Box that `rank` gave FTS5.
    drop(unsafe { Box::from_raw(p as *mut Query) });
}

unsafe extern "C" fn count_row(_: *const ffi::Fts5ExtensionApi, _: *mut ffi::Fts5Context, n: *mut c_void) -> c_int {
    // SAFETY: `n` is the counter `rank` passed to xQueryPhrase.
    unsafe { *(n as *mut i64) += 1 };
    ffi::SQLITE_OK
}

fn check(rc: c_int) -> Result<(), c_int> {
    if rc == ffi::SQLITE_OK { Ok(()) } else { Err(rc) }
}

macro_rules! api {
    ($api:expr, $f:ident) => {
        $api.$f.ok_or(ffi::SQLITE_MISUSE)?
    };
}

unsafe extern "C" fn rank_function(
    api: *const ffi::Fts5ExtensionApi,
    fts: *mut ffi::Fts5Context,
    ctx: *mut ffi::sqlite3_context,
    _: c_int,
    _: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: FTS5 calls this with valid pointers, for one row of a query.
    unsafe {
        match rank(&*api, fts) {
            Ok(score) => ffi::sqlite3_result_double(ctx, score),
            Err(rc) => ffi::sqlite3_result_error_code(ctx, rc),
        }
    }
}

/// `bm25(fts, 4.0, 2.0, 1.0)`, as FTS5 computes it (lower is better).
unsafe fn rank(api: &ffi::Fts5ExtensionApi, fts: *mut ffi::Fts5Context) -> Result<f64, c_int> {
    unsafe {
        let mut query = api!(api, xGetAuxdata)(fts, 0) as *const Query;
        if query.is_null() {
            let phrases = api!(api, xPhraseCount)(fts).max(0) as usize;
            let (mut rows, mut tokens) = (0i64, 0i64);
            check(api!(api, xRowCount)(fts, &mut rows))?;
            check(api!(api, xColumnTotalSize)(fts, -1, &mut tokens))?;
            let mut hits = vec![0i64; phrases];
            for (i, n) in hits.iter_mut().enumerate() {
                check(api!(api, xQueryPhrase)(fts, i as c_int, (n as *mut i64).cast(), Some(count_row)))?;
            }
            let shared = api!(api, xUserData)(fts) as *const Mutex<Option<Vec<i64>>>;
            if let Some(shared) = shared.as_ref() {
                *shared.lock().unwrap_or_else(|e| e.into_inner()) = Some(hits.clone());
            }
            let q = Box::into_raw(Box::new(Query {
                idf: hits.iter().map(|&n| idf(rows, n)).collect(),
                avgdl: tokens as f64 / rows.max(1) as f64,
            }));
            // On failure FTS5 frees the data itself.
            check(api!(api, xSetAuxdata)(fts, q.cast(), Some(drop_query)))?;
            query = q;
        }
        let query = &*query;
        let (length, freqs) = row(api, fts, query.idf.len())?;
        let score: f64 = freqs
            .iter()
            .zip(&query.idf)
            .map(|(&f, idf)| idf * (f * (K1 + 1.0)) / (f + K1 * (1.0 - B + B * length / query.avgdl)))
            .sum();
        Ok(-score)
    }
}

/// A row's length in words, and each phrase's count in it weighted by column.
unsafe fn row(
    api: &ffi::Fts5ExtensionApi,
    fts: *mut ffi::Fts5Context,
    phrases: usize,
) -> Result<(f64, Vec<f64>), c_int> {
    unsafe {
        let mut freqs = vec![0.0; phrases];
        let mut n: c_int = 0;
        check(api!(api, xInstCount)(fts, &mut n))?;
        for i in 0..n {
            let (mut phrase, mut col, mut off) = (0, 0, 0);
            check(api!(api, xInst)(fts, i, &mut phrase, &mut col, &mut off))?;
            if let Some(f) = freqs.get_mut(phrase as usize) {
                *f += WEIGHTS.get(col as usize).copied().unwrap_or(1.0);
            }
        }
        let mut length: c_int = 0;
        check(api!(api, xColumnSize)(fts, -1, &mut length))?;
        Ok((length as f64, freqs))
    }
}

unsafe extern "C" fn row_function(
    api: *const ffi::Fts5ExtensionApi,
    fts: *mut ffi::Fts5Context,
    ctx: *mut ffi::sqlite3_context,
    _: c_int,
    _: *mut *mut ffi::sqlite3_value,
) {
    // SAFETY: FTS5 calls this with valid pointers, for one row of a query.
    unsafe {
        let api = &*api;
        let described = (|| {
            let phrases = api!(api, xPhraseCount)(fts).max(0) as usize;
            let (length, freqs) = row(api, fts, phrases)?;
            let mut s = length.to_string();
            for f in freqs {
                s.push(' ');
                s.push_str(&f.to_string());
            }
            Ok::<_, c_int>(s)
        })();
        match described {
            Ok(s) => ffi::sqlite3_result_text(ctx, s.as_ptr().cast(), s.len() as c_int, ffi::SQLITE_TRANSIENT()),
            Err(rc) => ffi::sqlite3_result_error_code(ctx, rc),
        }
    }
}

/// An index's passage and word totals, from FTS5's averages record (`fts_data` row 1: a varint
/// row count, then a varint word count for each column).
pub fn totals(db: &Connection) -> Result<(i64, i64)> {
    use rusqlite::OptionalExtension;
    let block: Option<Vec<u8>> =
        db.query_row("SELECT block FROM fts_data WHERE id = 1", [], |r| r.get(0)).optional()?;
    let Some(block) = block else { return Ok((0, 0)) };
    let mut at = 0;
    let mut next = || {
        let (v, n) = varint(&block[at..])?;
        at += n;
        Some(v as i64)
    };
    let rows = next().unwrap_or(0);
    let mut tokens = 0;
    while let Some(t) = next() {
        tokens += t;
    }
    Ok((rows, tokens))
}

/// SQLite's varint: big-endian, seven bits a byte while the high bit is set, and all eight
/// bits of a ninth byte.
fn varint(b: &[u8]) -> Option<(u64, usize)> {
    let mut v: u64 = 0;
    for i in 0..9 {
        let c = *b.get(i)?;
        if i == 8 {
            return Some(((v << 8) | c as u64, 9));
        }
        v = (v << 7) | (c & 0x7f) as u64;
        if c & 0x80 == 0 {
            return Some((v, i + 1));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE VIRTUAL TABLE fts USING fts5(title, heading, text, content='', contentless_delete=1,
                 tokenize='porter unicode61 remove_diacritics 2');",
        )
        .unwrap();
        let rows = [
            ("Water", "", "Store a gallon of water per person per day."),
            ("Boiling water", "Altitude", "Water boils at a lower temperature at altitude, so boil it longer."),
            ("Fire", "Tinder", "Dry tinder catches a spark; add kindling, then fuel."),
            ("Shelter", "", "A shelter keeps you dry. Carry water and a tarp."),
        ];
        for (i, (t, h, x)) in rows.iter().enumerate() {
            db.execute(
                "INSERT INTO fts(rowid, title, heading, text) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![i as i64 + 1, t, h, x],
            )
            .unwrap();
        }
        db
    }

    #[test]
    fn scores_rows_as_fts5_does_and_reports_its_counts() {
        let db = index();
        let shared = register(&db).unwrap();
        let mut stmt = db
            .prepare(
                "SELECT rowid, almanac_rank(fts), bm25(fts, 4.0, 2.0, 1.0), almanac_row(fts) FROM fts
                 WHERE fts MATCH '\"water\" OR \"altitude\"' ORDER BY 2",
            )
            .unwrap();
        let rows: Vec<(i64, f64, f64, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].0, 2, "the boiling water passage first");
        for (_, mine, theirs, _) in &rows {
            assert!((mine - theirs).abs() < 1e-9, "{mine} vs {theirs}");
        }
        // Water is in three passages, altitude in one.
        assert_eq!(shared.lock().unwrap().clone(), Some(vec![3, 1]));

        // The same score again from the row's description and the index's totals.
        let (passages, tokens) = totals(&db).unwrap();
        assert_eq!(passages, 4);
        let stats = Stats { rows: passages, tokens, hits: vec![3, 1] };
        for (_, mine, _, described) in &rows {
            let (length, freqs) = parse_row(described);
            assert!((stats.score(length, &freqs) + mine).abs() < 1e-9);
        }
        // Boiling water: water once in the title (4) and once in the text; altitude once in the
        // heading (2) and once in the text.
        assert_eq!(parse_row(&rows[0].3).1, vec![5.0, 3.0]);
    }

    #[test]
    fn statistics_add_up_across_libraries() {
        let mut all = Stats::default();
        all.add(&Stats { rows: 10, tokens: 100, hits: vec![1, 2] });
        all.add(&Stats { rows: 5, tokens: 50, hits: vec![0, 3] });
        assert_eq!((all.rows, all.tokens, all.hits), (15, 150, vec![1, 5]));
        // A rarer word counts for more.
        let s = Stats { rows: 1000, tokens: 10_000, hits: vec![1, 500] };
        assert!(s.score(10.0, &[1.0, 0.0]) > s.score(10.0, &[0.0, 1.0]));
    }

    #[test]
    fn reads_varints() {
        assert_eq!(varint(&[0x05]), Some((5, 1)));
        assert_eq!(varint(&[0x81, 0x00]), Some((128, 2)));
        assert_eq!(varint(&[0xff; 9]), Some((u64::MAX, 9)));
        assert_eq!(varint(&[0x81]), None);
    }
}
