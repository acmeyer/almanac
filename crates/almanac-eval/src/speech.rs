//! Speech checks (`almanac-eval --speech DIR`): how well each way of listening writes down what's
//! said, and how quickly. They choose the speech model Almanac suggests.
//!
//! - **Read speech.** DIR holds recordings in LibriSpeech's layout: FLAC files, and in each folder
//!   a `.trans.txt` of what's said in them, such as LibriSpeech's test-clean set. `--recordings N`
//!   takes N of them, spread evenly over the speakers.
//! - **Almanac's kind of questions** (on a Mac): the sentences in `evals/speech.toml`, spoken by the
//!   Mac's own voices (`say`). They're clean, synthetic speech, so they test numbers, names and
//!   phrasing more than hearing.
//! - **Read aloud by** (with `--speaker MODEL`): the same sentences spoken by a speech model that
//!   speaks, and written down by each listener: a check that its voice is easy to understand.
//!
//! Each listening model given with -m runs in an engine of its own; `--apple` adds Apple's speech
//! recognition. The score is the word error rate: words wrong, missing or extra, per word said,
//! once both texts are normalized (case, punctuation, numbers written as words).

use std::path::{Path, PathBuf};
use std::time::Instant;

use almanac_core::Workspace;
use almanac_core::engine::{Engine, EngineOptions};
use almanac_core::voice::{self, Task};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub struct Options<'a> {
    pub recordings_dir: &'a Path,
    pub count: usize,
    pub listeners: &'a [String],
    pub apple: bool,
    pub speakers: &'a [String],
    pub phrases: &'a Path,
    pub out: &'a Path,
}

#[derive(Deserialize)]
struct Phrases {
    voices: Vec<String>,
    phrases: Vec<String>,
}

/// A recording and what's said in it.
#[derive(Clone)]
struct Clip {
    id: String,
    path: PathBuf,
    said: String,
    seconds: f64,
}

#[derive(Serialize)]
struct Heard {
    set: String,
    id: String,
    said: String,
    heard: String,
    errors: usize,
    words: usize,
    seconds: f64,
}

struct Score {
    listener: String,
    set: String,
    errors: usize,
    words: usize,
    audio: f64,
    took: f64,
    clips: usize,
    failed: usize,
    worst: Vec<Heard>,
}

pub async fn run(o: Options<'_>) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let ws = Workspace::open(tmp.path())?;
    let read = librispeech(o.recordings_dir, o.count)?;
    eprintln!("{} recordings of read speech", read.len());
    let phrases: Phrases = toml::from_str(&std::fs::read_to_string(o.phrases)?)
        .with_context(|| format!("reading {}", o.phrases.display()))?;
    let spoken = say_all(&phrases, &tmp.path().join("said"))?;
    if !spoken.is_empty() {
        eprintln!("{} questions spoken by the Mac's voices", spoken.len());
    }
    let mut sets: Vec<(String, Vec<Clip>)> = vec![("Read speech".into(), read)];
    if !spoken.is_empty() {
        sets.push(("Questions, Mac voices".into(), spoken));
    }
    for s in o.speakers {
        let clips = speak_all(&ws, s, &phrases.phrases, &tmp.path().join("spoken")).await?;
        sets.push((format!("Questions, {}", short(s)), clips));
    }

    let mut scores = Vec::new();
    let mut raw = Vec::new();
    for l in o.listeners {
        let file = find_voice_model(l)?;
        eprintln!("listening with {}", file.name);
        let engine = Engine::start_with(
            almanac_core::engine::find_binary()?,
            EngineOptions::for_speech(&ws, file.clone(), "listen.log"),
        )
        .await
        .with_context(|| format!("starting {}", file.name))?;
        let memory = rss_mb(engine.pid());
        let first = scores.len();
        for (set, clips) in &sets {
            let mut heard = Vec::new();
            for c in clips {
                let audio = std::fs::read(&c.path)?;
                let name = c.path.file_name().unwrap().to_string_lossy();
                let started = Instant::now();
                let text = engine.llm.transcribe(&audio, &name, "en").await;
                heard.push((c, text.map_err(|e| format!("{e:#}")), started.elapsed().as_secs_f64()));
            }
            let score = score(&file.name, set, heard, &mut raw);
            eprintln!("  {set}: {:.1}% words wrong", 100.0 * score.errors as f64 / score.words.max(1) as f64);
            scores.push(score);
        }
        let used = rss_mb(engine.pid()).max(memory);
        for s in &mut scores[first..] {
            s.listener = format!("{}{}", file.name, used.map(|m| format!(", {m} MB")).unwrap_or_default());
        }
        engine.stop().await;
    }
    if o.apple {
        let status = voice::apple::status("en-US").await;
        if !status.ready() {
            bail!(
                "Apple's speech recognition isn't ready here: {}",
                status.reason.or(status.status).unwrap_or_default()
            );
        }
        eprintln!("listening with Apple's speech recognition");
        for (set, clips) in &sets {
            // One run of the helper for the whole set: its time is shared out evenly.
            let paths: Vec<&Path> = clips.iter().map(|c| c.path.as_path()).collect();
            let started = Instant::now();
            let texts = voice::apple::transcribe(&paths, "en-US").await?;
            let each = started.elapsed().as_secs_f64() / clips.len().max(1) as f64;
            let heard = clips.iter().zip(texts).map(|(c, t)| (c, t.map_err(|e| format!("{e:#}")), each)).collect();
            let score = score("Apple", set, heard, &mut raw);
            eprintln!("  {set}: {:.1}% words wrong", 100.0 * score.errors as f64 / score.words.max(1) as f64);
            scores.push(score);
        }
    }
    report(&scores, &raw, o.out)
}

fn short(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_owned())
}

/// A speech model given on the command line: a .gguf file with its projector beside it.
fn find_voice_model(path: &str) -> Result<almanac_core::models::ModelFile> {
    let p = dunce::canonicalize(path).with_context(|| format!("{path} doesn't exist"))?;
    let home = tempfile::tempdir()?;
    let file = almanac_core::models::resolve(&Workspace::open(home.path())?, &p.to_string_lossy())?;
    if file.mmproj.as_deref().and_then(voice::task_of).is_none() {
        bail!("{path} has no projector beside it that hears or speaks");
    }
    Ok(file)
}

fn score(listener: &str, set: &str, heard: Vec<(&Clip, Result<String, String>, f64)>, raw: &mut Vec<Heard>) -> Score {
    let mut s = Score {
        listener: listener.to_owned(),
        set: set.to_owned(),
        errors: 0,
        words: 0,
        audio: 0.0,
        took: 0.0,
        clips: heard.len(),
        failed: 0,
        worst: Vec::new(),
    };
    let mut all = Vec::new();
    for (clip, text, took) in heard {
        let said = normalize(&clip.said);
        let (text, failed) = match text {
            Ok(t) => (t, false),
            Err(e) => (format!("[failed: {e}]"), true),
        };
        let errors = if failed { said.len() } else { distance(&said, &normalize(&text)) };
        s.failed += failed as usize;
        s.errors += errors;
        s.words += said.len();
        s.audio += clip.seconds;
        s.took += took;
        all.push(Heard {
            set: set.to_owned(),
            id: clip.id.clone(),
            said: clip.said.clone(),
            heard: text,
            errors,
            words: said.len(),
            seconds: took,
        });
    }
    all.sort_by_key(|h| std::cmp::Reverse(h.errors));
    for h in &all {
        raw.push(Heard { set: format!("{listener} / {}", h.set), ..clone_heard(h) });
    }
    s.worst = all.into_iter().filter(|h| h.errors > 0).take(5).collect();
    s
}

fn clone_heard(h: &Heard) -> Heard {
    Heard {
        set: h.set.clone(),
        id: h.id.clone(),
        said: h.said.clone(),
        heard: h.heard.clone(),
        errors: h.errors,
        words: h.words,
        seconds: h.seconds,
    }
}

fn report(scores: &[Score], raw: &[Heard], out: &Path) -> Result<()> {
    let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M");
    let mut md = format!("# Speech evals, {}\n\n", chrono::Local::now().format("%Y-%m-%d %H:%M"));
    md.push_str(
        "Words wrong: words missed, added or written wrong, per word said, after both texts are normalized. \
         Speed: seconds of audio written down per second, on this computer. Memory: the engine's, once loaded.\n\n",
    );
    md.push_str("| Listener | Recordings | Words wrong | Speed | Failed |\n|---|---|---|---|---|\n");
    for s in scores {
        md.push_str(&format!(
            "| {} | {}: {} | {:.1}% | {:.0}× | {} |\n",
            s.listener,
            s.set,
            s.clips,
            100.0 * s.errors as f64 / s.words.max(1) as f64,
            s.audio / s.took.max(1e-9),
            s.failed
        ));
    }
    md.push_str("\n## Most words wrong, per listener and set\n");
    for s in scores {
        if s.worst.is_empty() {
            continue;
        }
        md.push_str(&format!("\n### {} · {}\n\n", s.listener, s.set));
        for h in &s.worst {
            md.push_str(&format!(
                "- `{}` ({} of {} words wrong)\n  - said: {}\n  - heard: {}\n",
                h.id, h.errors, h.words, h.said, h.heard
            ));
        }
    }
    std::fs::create_dir_all(out.join("raw"))?;
    let path = out.join(format!("{stamp}-speech.md"));
    std::fs::write(&path, md)?;
    let lines: Vec<String> = raw.iter().filter_map(|h| serde_json::to_string(h).ok()).collect();
    std::fs::write(out.join("raw").join(format!("{stamp}-speech.jsonl")), lines.join("\n"))?;
    eprintln!("report: {}", path.display());
    Ok(())
}

/// N recordings from a LibriSpeech-style folder, spread evenly over its speakers.
fn librispeech(dir: &Path, n: usize) -> Result<Vec<Clip>> {
    let mut by_speaker: std::collections::BTreeMap<String, Vec<Clip>> = Default::default();
    let mut found = Vec::new();
    walk(dir, &mut found);
    for path in &found {
        let path = path.as_path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if !name.ends_with(".trans.txt") {
            continue;
        }
        for line in std::fs::read_to_string(path)?.lines() {
            let Some((id, said)) = line.split_once(' ') else { continue };
            let flac = path.with_file_name(format!("{id}.flac"));
            if !flac.is_file() {
                continue;
            }
            let speaker = id.split('-').next().unwrap_or_default().to_owned();
            let seconds = flac_seconds(&flac).unwrap_or(0.0);
            by_speaker.entry(speaker).or_default().push(Clip { id: id.into(), path: flac, said: said.into(), seconds });
        }
    }
    if by_speaker.is_empty() {
        bail!("no LibriSpeech recordings (FLAC files with a .trans.txt) in {}", dir.display());
    }
    for clips in by_speaker.values_mut() {
        clips.sort_by(|a, b| a.id.cmp(&b.id));
    }
    let mut picked = Vec::new();
    let mut round = 0;
    while picked.len() < n {
        let before = picked.len();
        for clips in by_speaker.values() {
            if let Some(c) = clips.get(round)
                && picked.len() < n
            {
                picked.push(c.clone());
            }
        }
        if picked.len() == before {
            break;
        }
        round += 1;
    }
    Ok(picked)
}

/// Every file under `dir`.
fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, found);
        } else {
            found.push(p);
        }
    }
}

/// Each phrase spoken by each of the Mac's voices that's here. None elsewhere.
fn say_all(p: &Phrases, dir: &Path) -> Result<Vec<Clip>> {
    if !cfg!(target_os = "macos") {
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(dir)?;
    let mut clips = Vec::new();
    for v in &p.voices {
        for (i, text) in p.phrases.iter().enumerate() {
            let path = dir.join(format!("{}-{i:02}.wav", v.replace(' ', "_")));
            let ok = std::process::Command::new("say")
                .args(["-v", v, "-o"])
                .arg(&path)
                .args(["--data-format=LEI16@16000", text])
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                eprintln!("the Mac has no voice called {v}: skipped");
                break;
            }
            let seconds = wav_seconds(&path).unwrap_or(0.0);
            clips.push(Clip { id: format!("{v} {i:02}"), path, said: text.clone(), seconds });
        }
    }
    Ok(clips)
}

/// Each phrase spoken by a speech model that speaks.
async fn speak_all(ws: &Workspace, model: &str, phrases: &[String], dir: &Path) -> Result<Vec<Clip>> {
    let file = find_voice_model(model)?;
    if file.mmproj.as_deref().and_then(voice::task_of) != Some(Task::Speak) {
        bail!("{model} doesn't speak");
    }
    std::fs::create_dir_all(dir)?;
    let engine = Engine::start_with(
        almanac_core::engine::find_binary()?,
        EngineOptions::for_speech(ws, file.clone(), "speak.log"),
    )
    .await?;
    let mut clips = Vec::new();
    let mut audio = 0.0;
    let started = Instant::now();
    for (i, text) in phrases.iter().enumerate() {
        let wav = engine.llm.speak(text, "", 1.0).await?;
        let path = dir.join(format!("{}-{i:02}.wav", file.name));
        std::fs::write(&path, wav)?;
        let seconds = wav_seconds(&path).unwrap_or(0.0);
        audio += seconds;
        clips.push(Clip { id: format!("{} {i:02}", file.name), path, said: text.clone(), seconds });
    }
    eprintln!(
        "{} spoke {:.0} s of audio in {:.1} s ({} MB)",
        file.name,
        audio,
        started.elapsed().as_secs_f64(),
        rss_mb(engine.pid()).unwrap_or(0)
    );
    engine.stop().await;
    Ok(clips)
}

/// The engine's memory in MB, from `ps`.
fn rss_mb(pid: Option<u32>) -> Option<u64> {
    let out = std::process::Command::new("ps").args(["-o", "rss=", "-p", &pid?.to_string()]).output().ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok().map(|kb| kb / 1024)
}

fn flac_seconds(path: &Path) -> Option<f64> {
    let b = std::fs::read(path).ok()?;
    // "fLaC", a 4-byte block header, then STREAMINFO: sample rate (20 bits) and total samples
    // (36 bits) start 10 bytes in.
    if b.len() < 26 || &b[..4] != b"fLaC" {
        return None;
    }
    let s = &b[8..];
    let rate = ((s[10] as u64) << 12) | ((s[11] as u64) << 4) | ((s[12] as u64) >> 4);
    let total = (((s[13] & 0x0f) as u64) << 32)
        | ((s[14] as u64) << 24)
        | ((s[15] as u64) << 16)
        | ((s[16] as u64) << 8)
        | (s[17] as u64);
    (rate > 0).then(|| total as f64 / rate as f64)
}

fn wav_seconds(path: &Path) -> Option<f64> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 12 || &b[..4] != b"RIFF" {
        return None;
    }
    // The format and data chunks, wherever they are: `say` puts a JUNK chunk first.
    let (mut rate, mut block) = (0.0, 0.0);
    let mut i = 12;
    while i + 8 <= b.len() {
        let size = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let body = &b[i + 8..];
        match &b[i..i + 4] {
            b"fmt " if body.len() >= 14 => {
                rate = u32::from_le_bytes(body[4..8].try_into().ok()?) as f64;
                block = u16::from_le_bytes(body[12..14].try_into().ok()?) as f64;
            }
            b"data" => {
                let size = if size == u32::MAX as usize { body.len() } else { size.min(body.len()) };
                return (rate > 0.0 && block > 0.0).then(|| size as f64 / block / rate);
            }
            _ => {}
        }
        i += 8 + size + (size & 1);
    }
    None
}

/// Words in a comparable form: lower case, no punctuation, numbers and symbols written as words.
fn normalize(text: &str) -> Vec<String> {
    let mut t = text.to_lowercase().replace('%', " percent ").replace('&', " and ").replace('°', " degrees ");
    for (a, b) in [("’", "'"), ("‘", "'"), ("—", " "), ("–", " ")] {
        t = t.replace(a, b);
    }
    let mut words = Vec::new();
    for raw in t.split(|c: char| c.is_whitespace() || c == '-' || c == '/') {
        let w: String =
            raw.chars().filter(|c| c.is_alphanumeric() || *c == '\'' || *c == '.' || *c == ',' || *c == ':').collect();
        let w = w.trim_matches(|c: char| c == '\'' || c == '.' || c == ',' || c == ':');
        if w.is_empty() {
            continue;
        }
        if let Some(spoken) = number_words(w) {
            words.extend(spoken.split(' ').map(str::to_owned));
            continue;
        }
        let w: String = w.chars().filter(|c| c.is_alphanumeric() || *c == '\'').collect();
        let w = match w.as_str() {
            "mr" => "mister",
            "mrs" => "missus",
            "dr" => "doctor",
            "st" => "saint",
            "ok" => "okay",
            other => other,
        };
        if !w.is_empty() {
            words.push(w.to_owned());
        }
    }
    words
}

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

fn below_thousand(n: u64) -> String {
    let mut parts = Vec::new();
    if n >= 100 {
        parts.push(format!("{} hundred", ONES[(n / 100) as usize]));
    }
    let r = n % 100;
    if r >= 20 {
        parts.push(if r.is_multiple_of(10) {
            TENS[(r / 10) as usize].to_owned()
        } else {
            format!("{} {}", TENS[(r / 10) as usize], ONES[(r % 10) as usize])
        });
    } else if r > 0 || n == 0 {
        parts.push(ONES[r as usize].to_owned());
    }
    parts.join(" ")
}

fn cardinal(n: u64) -> String {
    if n == 0 {
        return "zero".into();
    }
    let mut parts = Vec::new();
    for (size, name) in [(1_000_000_000, "billion"), (1_000_000, "million"), (1_000, "thousand")] {
        if !(n / size).is_multiple_of(1000) && n >= size {
            parts.push(format!("{} {name}", below_thousand(n / size % 1000)));
        }
    }
    if !n.is_multiple_of(1000) {
        parts.push(below_thousand(n % 1000));
    }
    parts.join(" ")
}

/// A year as it's read aloud: 1984 is "nineteen eighty four".
fn year(n: u64) -> String {
    let (hi, lo) = (n / 100, n % 100);
    match lo {
        0 => format!("{} hundred", cardinal(hi)),
        1..=9 => format!("{} oh {}", cardinal(hi), cardinal(lo)),
        _ => format!("{} {}", cardinal(hi), cardinal(lo)),
    }
}

fn ordinal(words: String) -> String {
    let (head, last) = words.rsplit_once(' ').map_or(("", words.as_str()), |(h, l)| (h, l));
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        l if l.ends_with('y') => format!("{}ieth", &l[..l.len() - 1]),
        l => format!("{l}th"),
    };
    if head.is_empty() { last } else { format!("{head} {last}") }
}

/// A number written in digits, as words: "8", "1,000", "8.25", "21st", "4:30". None for other words.
fn number_words(w: &str) -> Option<String> {
    if !w.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    for suffix in ["st", "nd", "rd", "th"] {
        if let Some(n) = w.strip_suffix(suffix).and_then(|d| d.parse::<u64>().ok()) {
            return Some(ordinal(cardinal(n)));
        }
    }
    if let Some((h, m)) = w.split_once(':') {
        let (h, m) = (h.parse::<u64>().ok()?, m.parse::<u64>().ok()?);
        return Some(match m {
            0 => cardinal(h),
            1..=9 => format!("{} oh {}", cardinal(h), cardinal(m)),
            _ => format!("{} {}", cardinal(h), cardinal(m)),
        });
    }
    let plain = w.replace(',', "");
    if let Some((whole, frac)) = plain.split_once('.') {
        let whole = whole.parse::<u64>().ok()?;
        if frac.is_empty() || !frac.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let digits: Vec<&str> = frac.chars().map(|c| ONES[c.to_digit(10).unwrap() as usize]).collect();
        return Some(format!("{} point {}", cardinal(whole), digits.join(" ")));
    }
    let n = plain.parse::<u64>().ok()?;
    if !w.contains(',') && (1100..2000).contains(&n) {
        return Some(year(n));
    }
    Some(cardinal(n))
}

/// Words missed, added or changed to get from `said` to `heard`.
fn distance(said: &[String], heard: &[String]) -> usize {
    let mut row: Vec<usize> = (0..=heard.len()).collect();
    for (i, s) in said.iter().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, h) in heard.iter().enumerate() {
            let next = (prev + (s != h) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[heard.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> String {
        normalize(s).join(" ")
    }

    #[test]
    fn writes_numbers_and_symbols_as_words() {
        assert_eq!(n("Add 8 drops of 6% bleach."), "add eight drops of six percent bleach");
        assert_eq!(n("ADD EIGHT DROPS OF SIX PERCENT BLEACH"), "add eight drops of six percent bleach");
        assert_eq!(n("8.25%"), "eight point two five percent");
        assert_eq!(n("1,250 people"), "one thousand two hundred fifty people");
        assert_eq!(n("In 1984, Mr. Smith"), "in nineteen eighty four mister smith");
        assert_eq!(n("the 21st of May at 4:30"), "the twenty first of may at four thirty");
        assert_eq!(n("twenty-five"), "twenty five");
        assert_eq!(n("It's 25°C"), "it's twenty five degrees c");
        assert_eq!(n("in 2005"), "in two thousand five");
        assert_eq!(n("1900"), "nineteen hundred");
    }

    #[test]
    fn counts_words_missed_added_and_changed() {
        let w = |s: &str| normalize(s);
        assert_eq!(distance(&w("the cat sat"), &w("the cat sat")), 0);
        assert_eq!(distance(&w("the cat sat"), &w("the bat sat down")), 2);
        assert_eq!(distance(&w("the cat sat"), &w("")), 3);
    }

    #[test]
    fn finds_a_wav_files_length_past_other_chunks() {
        // As `say` writes them: a JUNK chunk before the format.
        let mut b = b"RIFF\0\0\0\0WAVE".to_vec();
        b.extend(b"JUNK");
        b.extend(28u32.to_le_bytes());
        b.extend([0u8; 28]);
        b.extend(b"fmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes()); // PCM
        b.extend(1u16.to_le_bytes()); // mono
        b.extend(16_000u32.to_le_bytes());
        b.extend(32_000u32.to_le_bytes());
        b.extend(2u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend(48_000u32.to_le_bytes());
        b.extend(vec![0u8; 48_000]);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("say.wav");
        std::fs::write(&path, b).unwrap();
        assert_eq!(wav_seconds(&path), Some(1.5));
    }
}
