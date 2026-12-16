//! Search checks for packs (`almanac-eval --packs DIR`): for each question in `evals/packs.toml`,
//! does a document that answers it come up among the results the assistant sees? No model is
//! needed, so they run in seconds.
//!
//! Each case is looked up twice: across every pack in DIR (what the assistant gets), and in its
//! own pack alone, which tells a pack whose search ranks badly from results lost in the merge.
//!
//! A pack that comes in sizes (`wikipedia-lite`, `wikipedia`, `wikipedia-full`) is checked in one
//! size, the standard one if it's there (the full one with `--full`): someone installs one size,
//! and three copies of Wikipedia would crowd each other out. A case names the pack without the
//! size, or with it (`textbooks-full`) for what only that size has, and is then checked only
//! when that size is the one in use.

use std::path::Path;

use almanac_core::Workspace;
use almanac_core::library::Libraries;
use almanac_core::pack;
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::Deserialize;

/// How many results the assistant's search tool returns.
const SEEN: usize = 8;

#[derive(Deserialize)]
struct CaseFile {
    case: Vec<Case>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    pack: String,
    query: String,
    expect: String,
}

struct Outcome {
    id: String,
    pack: String,
    query: String,
    /// 1-based rank of the first answering result, across all packs and in the pack alone.
    rank_all: Option<usize>,
    rank_pack: Option<usize>,
    top: Vec<String>,
}

pub fn run(packs_dir: &Path, cases: &Path, only: Option<&str>, full: bool, out: &Path) -> Result<()> {
    let file: CaseFile =
        toml::from_str(&std::fs::read_to_string(cases).with_context(|| format!("reading {}", cases.display()))?)
            .with_context(|| format!("in {}", cases.display()))?;

    let home = tempfile::tempdir()?;
    let ws = Workspace::open(home.path())?;
    std::fs::create_dir_all(ws.packs_dir())?;
    // One size of each pack: the standard size, else the full one, else the lite one (the full
    // size first, with `--full`).
    let mut found: Vec<(std::path::PathBuf, pack::Manifest)> = Vec::new();
    for path in pack::files_in(packs_dir) {
        let m = pack::read_manifest(&path)?;
        found.push((path, m));
    }
    let preference = |slug: &str| match slug.rsplit_once('-') {
        Some((_, "full")) => usize::from(!full),
        Some((_, "lite")) => 2,
        _ => usize::from(full),
    };
    found.sort_by_key(|(_, m)| (family(&m.slug).to_owned(), preference(&m.slug)));
    found.dedup_by(|b, a| {
        let same = family(&a.1.slug) == family(&b.1.slug);
        if same {
            eprintln!("{} isn't checked: {} is", b.1.name, a.1.name);
        }
        same
    });
    let mut slugs = Vec::new();
    for (path, m) in found {
        let real = dunce::canonicalize(&path)?;
        let link = ws.packs_dir().join(format!("{}.{}", m.slug, pack::EXTENSION));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &link)?;
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&real, &link)?;
        eprintln!("{} ({} documents)", m.name, m.docs);
        slugs.push(m.slug);
    }
    if slugs.is_empty() {
        bail!("no packs (.almanac files) in {}", packs_dir.display());
    }
    let libs = Libraries::open(&ws, None)?;

    let mut outcomes = Vec::new();
    let mut skipped = 0;
    for case in &file.case {
        if only.is_some_and(|o| !case.id.contains(o) && !case.pack.contains(o)) {
            continue;
        }
        // A case that names a size is for that size only.
        let sized = family(&case.pack) != case.pack;
        let Some(slug) = slugs.iter().find(|s| if sized { **s == case.pack } else { family(s) == case.pack }).cloned()
        else {
            skipped += 1;
            continue;
        };
        let want = Regex::new(&case.expect).with_context(|| format!("case {}: bad pattern", case.id))?;
        let rank = |hits: &[almanac_core::library::Hit]| {
            hits.iter().position(|h| h.id.starts_with(&format!("{slug}:")) && want.is_match(&h.title)).map(|i| i + 1)
        };
        let all = libs.search(&case.query, None, SEEN)?;
        let alone = libs.search(&case.query, Some(&slug), SEEN)?;
        let o = Outcome {
            id: case.id.clone(),
            pack: slug.clone(),
            query: case.query.clone(),
            rank_all: rank(&all),
            rank_pack: rank(&alone),
            top: all.iter().take(4).map(|h| format!("{} ({})", h.title, h.library)).collect(),
        };
        let show = |r: Option<usize>| r.map_or("-".to_owned(), |r| r.to_string());
        eprintln!(
            "  {} {}/{}: {} across packs, {} alone",
            if o.rank_all.is_some() { "ok  " } else { "MISS" },
            o.pack,
            o.id,
            show(o.rank_all),
            show(o.rank_pack)
        );
        outcomes.push(o);
    }
    if outcomes.is_empty() {
        bail!("no cases for these packs");
    }

    let date = chrono::Local::now().format("%Y-%m-%d-%H%M").to_string();
    let report = report(&outcomes, skipped, &date);
    std::fs::create_dir_all(out)?;
    let path = out.join(format!("{date}-packs.md"));
    std::fs::write(&path, &report)?;
    println!("{report}");
    eprintln!("Report: {}", path.display());
    Ok(())
}

fn report(outcomes: &[Outcome], skipped: usize, date: &str) -> String {
    let n = outcomes.len();
    let found = outcomes.iter().filter(|o| o.rank_all.is_some()).count();
    let first = outcomes.iter().filter(|o| o.rank_all == Some(1)).count();
    let alone = outcomes.iter().filter(|o| o.rank_pack.is_some()).count();
    let mut s = format!("# Pack search checks, {date}\n\n");
    s += &format!(
        "An answering document is in the top {SEEN} results for {found} of {n} questions ({first} ranked first), \
         and for {alone} of {n} when each pack is searched alone."
    );
    if skipped > 0 {
        s += &format!(" {skipped} questions were skipped: their packs weren't there.");
    }
    s += "\n\n| Pack | Question | Rank | Alone |\n|---|---|---|---|\n";
    let show = |r: Option<usize>| r.map_or("–".to_owned(), |r| r.to_string());
    for o in outcomes {
        s += &format!("| {} | {} | {} | {} |\n", o.pack, o.query, show(o.rank_all), show(o.rank_pack));
    }
    let missed: Vec<&Outcome> = outcomes.iter().filter(|o| o.rank_all.is_none()).collect();
    if !missed.is_empty() {
        s += "\n## Missed\n\n";
        for o in missed {
            s += &format!("- **{}** ({}): {}\n", o.query, o.id, o.top.join("; "));
        }
    }
    s
}

/// A pack's slug without its size: `wikipedia-lite` and `wikipedia-full` are sizes of `wikipedia`.
fn family(slug: &str) -> &str {
    slug.strip_suffix("-lite").or_else(|| slug.strip_suffix("-full")).unwrap_or(slug)
}
