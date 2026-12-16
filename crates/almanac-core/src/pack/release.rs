//! Getting a pack ready to publish, and putting a published one back together.
//!
//! A published pack is its `.almanac` file compressed with zstd (long-distance matching over a
//! 128 MB window, with a checksum in the stream) and cut into parts under GitHub's 2 GB limit
//! on a release file: `<slug>-<version>.almanac.zst.001`, `.002` and so on. The catalog
//! (`packs/catalog.json`) lists each part's address, size and SHA-256, and the SHA-256 of the
//! pack file they make.

use std::cell::Cell;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{EXTENSION, Manifest, read_manifest};

/// Where published packs are: each is a release of this repository, tagged [`release_tag`].
pub const RELEASES: &str = "https://github.com/acmeyer/almanac/releases/download";

/// A pack version's release tag, such as `pack-survival-2026-12`.
pub fn release_tag(m: &Manifest) -> String {
    format!("pack-{}-{}", m.slug, m.version)
}

/// The largest part: GitHub refuses release files of 2 GiB or more.
pub const PART_SIZE: u64 = 1900 * 1024 * 1024;
/// zstd's window, as a power of two: matches reach back 128 MB.
const WINDOW_LOG: u32 = 27;

/// The packs Almanac offers to download: `packs/catalog.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub format: u32,
    pub packs: Vec<CatalogPack>,
}

impl Default for Catalog {
    fn default() -> Self {
        Catalog { format: 1, packs: Vec::new() }
    }
}

/// A pack in the catalog: its manifest, and where to download it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogPack {
    #[serde(flatten)]
    pub manifest: Manifest,
    /// The pack file's size once installed, and its SHA-256.
    pub size: u64,
    pub sha256: String,
    pub parts: Vec<Part>,
}

impl CatalogPack {
    /// How much there is to download.
    pub fn download_size(&self) -> u64 {
        self.parts.iter().map(|p| p.size).sum()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Part {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

impl Catalog {
    pub fn load(path: &Path) -> Result<Catalog> {
        if !path.exists() {
            return Ok(Catalog::default());
        }
        let text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("{} isn't a pack catalog", path.display()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))
    }

    /// The catalog in this repository when Almanac was built, to check downloaded packs against.
    pub fn built_in() -> Catalog {
        serde_json::from_str(include_str!("../../../../packs/catalog.json")).unwrap_or_default()
    }

    /// The pack these are the parts of, going by the first part's file name.
    pub fn entry_for(&self, parts: &[PathBuf]) -> Option<&CatalogPack> {
        let first = parts.first()?.file_name()?.to_str()?;
        self.packs.iter().find(|p| p.parts.first().is_some_and(|q| part_name(&q.url) == first))
    }

    /// Adds a pack, or replaces the entry with its slug (the catalog lists each pack's latest
    /// version; older ones stay on their releases).
    pub fn put(&mut self, pack: CatalogPack) {
        match self.packs.iter_mut().find(|p| p.manifest.slug == pack.manifest.slug) {
            Some(old) => *old = pack,
            None => self.packs.push(pack),
        }
    }
}

/// How to compress a pack for publishing.
pub struct ReleaseOptions {
    /// Where the parts go: each part's URL is this followed by its file name.
    pub base_url: String,
    pub level: i32,
    pub threads: u32,
    pub part_size: u64,
}

/// Compresses a pack and cuts it into parts in `out_dir`, named after its slug and version,
/// replacing earlier parts of that version. `progress` gets the bytes of the pack read so far
/// and its size.
pub fn release(
    pack: &Path,
    out_dir: &Path,
    opts: &ReleaseOptions,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<CatalogPack> {
    let manifest = read_manifest(pack)?;
    let total = std::fs::metadata(pack)?.len();
    std::fs::create_dir_all(out_dir)?;
    let stem = format!("{}-{}.{EXTENSION}.zst", manifest.slug, manifest.version);
    for old in parts_of(&out_dir.join(format!("{stem}.001"))) {
        std::fs::remove_file(old)?;
    }

    let mut sink = PartWriter::new(out_dir, &stem, opts.part_size);
    let mut enc = zstd::stream::Encoder::new(&mut sink, opts.level)?;
    enc.long_distance_matching(true)?;
    enc.window_log(WINDOW_LOG)?;
    enc.include_checksum(true)?;
    enc.set_pledged_src_size(Some(total))?;
    if opts.threads > 1 {
        enc.multithread(opts.threads)?;
    }
    let mut input = File::open(pack)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 4 << 20];
    let mut done = 0u64;
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        enc.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, total);
    }
    enc.finish()?;
    let parts = sink.finish()?;
    let base = opts.base_url.trim_end_matches('/');
    Ok(CatalogPack {
        manifest,
        size: total,
        sha256: hex::encode(hash.finalize()),
        parts: parts
            .into_iter()
            .map(|(path, size, sha256)| {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                Part { url: format!("{base}/{name}"), size, sha256 }
            })
            .collect(),
    })
}

/// A part's file name: the end of its address.
fn part_name(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

// Downloading a published pack

/// Where a pack's parts are kept while it downloads: `downloads/<slug>-<version>/` in Almanac's
/// folder. They stay until the pack is installed, so an interrupted download picks up again.
pub fn download_dir(root: &Path, p: &CatalogPack) -> PathBuf {
    root.join("downloads").join(format!("{}-{}", p.manifest.slug, p.manifest.version))
}

fn part_file(dir: &Path, part: &Part) -> PathBuf {
    dir.join(part_name(&part.url))
}

/// Bytes of a pack already downloaded: finished parts and the unfinished one.
pub fn downloaded(root: &Path, p: &CatalogPack) -> u64 {
    let dir = download_dir(root, p);
    p.parts
        .iter()
        .map(|part| {
            let f = part_file(&dir, part);
            let mut unfinished = f.clone().into_os_string();
            unfinished.push(".part");
            std::fs::metadata(&f).or_else(|_| std::fs::metadata(&unfinished)).map_or(0, |m| m.len())
        })
        .sum()
}

/// Stops before a download that wouldn't fit: the parts and the pack unpacked from them are
/// both on disk until it's installed.
pub fn check_space(root: &Path, p: &CatalogPack) -> Result<()> {
    let need = p.download_size().saturating_sub(downloaded(root, p)) + p.size;
    if let Some(free) = crate::fsutil::free_space(root)
        && free < need + (256 << 20)
    {
        bail!(
            "{} needs {} free while it installs (the download, then the pack unpacked from it), and this disk has {}.",
            p.manifest.name,
            gb(need),
            gb(free)
        );
    }
    Ok(())
}

fn gb(n: u64) -> String {
    if n >= 1_000_000_000 { format!("{:.1} GB", n as f64 / 1e9) } else { format!("{} MB", n.div_ceil(1_000_000)) }
}

/// Downloads a pack's parts from its release into [`download_dir`], resuming any that were
/// interrupted and checking each against the catalog's SHA-256. `progress` gets the bytes
/// downloaded of all the parts, and their total. Install them with [`install_downloaded`].
pub async fn download_parts(
    root: &Path,
    p: &CatalogPack,
    progress: &mut (dyn FnMut(u64, u64) + Send),
) -> Result<Vec<PathBuf>> {
    let dir = download_dir(root, p);
    let total = p.download_size();
    let mut before = 0;
    let mut parts = Vec::new();
    for part in &p.parts {
        let dest = part_file(&dir, part);
        let mut each = |done: u64, _: Option<u64>| progress(before + done, total);
        if let Err(e) = super::fetch::fetch(&part.url, &dest, &part.sha256, &mut each).await {
            // Keeps what's downloaded for next time; removes the folder only if there's none.
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }
        before += part.size;
        parts.push(dest);
    }
    Ok(parts)
}

/// Installs a pack downloaded with [`download_parts`]: puts the parts together and unpacks
/// them into `packs_dir`, checking the pack's SHA-256, then deletes the download.
pub fn install_downloaded(
    root: &Path,
    packs_dir: &Path,
    p: &CatalogPack,
    parts: &[PathBuf],
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Manifest> {
    let (_, m) = assemble(parts, packs_dir, Some(&p.sha256), progress)?;
    let _ = std::fs::remove_dir_all(download_dir(root, p));
    Ok(m)
}

/// Checks a published pack's parts against its catalog entry before they're put together: that
/// each one is there, with the size and SHA-256 the catalog gives. `progress` gets the bytes
/// checked so far and their total.
pub fn check_parts(parts: &[PathBuf], entry: &CatalogPack, progress: &mut dyn FnMut(u64, u64)) -> Result<()> {
    let count = entry.parts.len();
    // Sizes first: a missing or unfinished download shows up without reading anything.
    for (i, want) in entry.parts.iter().enumerate() {
        let name = part_name(&want.url);
        let Some(path) = parts.get(i).filter(|p| p.file_name().and_then(|n| n.to_str()) == Some(name)) else {
            bail!("part {} of {count}, {name}, is missing: download it into the same folder as the others", i + 1);
        };
        let size = std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?.len();
        if size != want.size {
            bail!(
                "{name} is {size} bytes, not {}: its download is unfinished or damaged. Download it again.",
                want.size
            );
        }
    }
    if parts.len() > count {
        bail!(
            "there are {} parts, but the catalog lists {count} for {} {}: they're from another release",
            parts.len(),
            entry.manifest.name,
            entry.manifest.version
        );
    }
    let total = entry.download_size();
    let mut done = 0;
    for (path, want) in parts.iter().zip(&entry.parts) {
        let got = super::fetch::sha256_file_with_progress(path, &mut |n| progress(done + n, total))?;
        if !got.eq_ignore_ascii_case(&want.sha256) {
            bail!(
                "{} doesn't match the catalog (its SHA-256 is {got}, not {}): it's damaged or from another \
                 release. Download it again, or, if it's newer than this copy of Almanac, pass the current \
                 packs/catalog.json with --catalog.",
                part_name(&want.url),
                want.sha256
            );
        }
        done += want.size;
    }
    Ok(())
}

/// Whether a file is a published (compressed) pack or one of its parts.
pub fn is_compressed(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    name.ends_with(".zst") || part_number(&name).is_some()
}

/// All the parts of a published pack, in order, given any one of them; or the file itself,
/// for a pack compressed whole (`….zst`).
pub fn parts_of(path: &Path) -> Vec<PathBuf> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let Some((stem, _)) = part_number(&name) else {
        return if path.exists() { vec![path.to_path_buf()] } else { Vec::new() };
    };
    let dir = path.parent().unwrap_or(Path::new("."));
    (1..).map(|i| dir.join(format!("{stem}.{i:03}"))).take_while(|p| p.exists()).collect()
}

/// `name.zst.003` → (`name.zst`, 3).
fn part_number(name: &str) -> Option<(&str, u32)> {
    let (stem, n) = name.rsplit_once('.')?;
    if n.len() == 3 && n.bytes().all(|b| b.is_ascii_digit()) && stem.to_lowercase().ends_with(".zst") {
        Some((stem, n.parse().ok()?))
    } else {
        None
    }
}

/// Puts a published pack back together in `dir`: joins its parts, decompresses them, checks
/// the stream's own checksum (and `sha256`, the pack file's, when the catalog gives one), and
/// saves it as `<slug>.almanac`, replacing an older copy. `progress` gets compressed bytes
/// read so far and their total.
pub fn assemble(
    parts: &[PathBuf],
    dir: &Path,
    sha256: Option<&str>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(PathBuf, Manifest)> {
    if parts.is_empty() {
        bail!("no parts to put together");
    }
    let mut files = VecDeque::new();
    let mut total = 0;
    for p in parts {
        files.push_back(File::open(p).with_context(|| format!("opening {}", p.display()))?);
        total += std::fs::metadata(p)?.len();
    }
    let read = Rc::new(Cell::new(0u64));
    let joined = Joined { files, read: read.clone() };
    let mut dec = zstd::stream::read::Decoder::new(joined)?;
    dec.window_log_max(WINDOW_LOG)?;

    std::fs::create_dir_all(dir)?;
    // Its own name, so two packs can be unpacked at once.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = dir.join(format!(".incoming-{}-{n}.almanac.part", std::process::id()));
    let result = (|| -> Result<(PathBuf, Manifest)> {
        let mut out = BufWriter::new(File::create(&tmp)?);
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 4 << 20];
        loop {
            let n = dec.read(&mut buf).context("the pack is damaged (a part may be missing or incomplete)")?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n])?;
            progress(read.get(), total);
        }
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        let got = hex::encode(hash.finalize());
        if let Some(want) = sha256
            && !got.eq_ignore_ascii_case(want)
        {
            bail!("the pack's checksum doesn't match the catalog's");
        }
        let manifest = read_manifest(&tmp)?;
        let dest = dir.join(format!("{}.{EXTENSION}", manifest.slug));
        if dest.exists() || dest.is_symlink() {
            std::fs::remove_file(&dest)?;
        }
        std::fs::rename(&tmp, &dest)?;
        Ok((dest, manifest))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Writes a stream into numbered part files of at most `limit` bytes, hashing each.
struct PartWriter {
    dir: PathBuf,
    stem: String,
    limit: u64,
    file: Option<(PathBuf, BufWriter<File>)>,
    written: u64,
    hash: Sha256,
    done: Vec<(PathBuf, u64, String)>,
}

impl PartWriter {
    fn new(dir: &Path, stem: &str, limit: u64) -> PartWriter {
        PartWriter {
            dir: dir.to_path_buf(),
            stem: stem.to_owned(),
            limit: limit.max(1),
            file: None,
            written: 0,
            hash: Sha256::new(),
            done: Vec::new(),
        }
    }

    fn close(&mut self) -> io::Result<()> {
        if let Some((path, f)) = self.file.take() {
            f.into_inner().map_err(|e| e.into_error())?.sync_all()?;
            let hash = std::mem::replace(&mut self.hash, Sha256::new());
            self.done.push((path, self.written, hex::encode(hash.finalize())));
        }
        Ok(())
    }

    fn finish(mut self) -> io::Result<Vec<(PathBuf, u64, String)>> {
        self.close()?;
        Ok(self.done)
    }
}

impl Write for PartWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.file.is_none() || self.written >= self.limit {
            self.close()?;
            let path = self.dir.join(format!("{}.{:03}", self.stem, self.done.len() + 1));
            self.file = Some((path.clone(), BufWriter::new(File::create(&path)?)));
            self.written = 0;
        }
        let n = buf.len().min((self.limit - self.written) as usize);
        let (_, f) = self.file.as_mut().expect("a part is open");
        f.write_all(&buf[..n])?;
        self.hash.update(&buf[..n]);
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some((_, f)) => f.flush(),
            None => Ok(()),
        }
    }
}

/// Reads files one after another, counting the bytes read.
struct Joined {
    files: VecDeque<File>,
    read: Rc<Cell<u64>>,
}

impl Read for Joined {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while let Some(f) = self.files.front_mut() {
            let n = f.read(buf)?;
            if n > 0 {
                self.read.set(self.read.get() + n as u64);
                return Ok(n);
            }
            self.files.pop_front();
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::index::{BuiltDoc, Index};
    use crate::library::split::split;
    use crate::pack::MANIFEST_KEY;

    fn make_pack(path: &Path) -> Manifest {
        let mut idx = Index::create_for_build(&path.with_extension("building")).unwrap();
        // Text that doesn't compress much, so the pack needs several small parts.
        let mut seed = 7u64;
        let docs: Vec<BuiltDoc> = (0..40)
            .map(|i| {
                let words: Vec<String> = (0..400)
                    .map(|_| {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                        format!("w{:x}", seed >> 44)
                    })
                    .collect();
                let text = format!("# Doc {i}\n\n{}", words.join(" "));
                BuiltDoc {
                    path: format!("d/{i}"),
                    title: format!("Doc {i}"),
                    url: None,
                    source: Some("test".into()),
                    license: None,
                    size: text.len() as i64,
                    passages: split(&text),
                }
            })
            .collect();
        idx.add_batch(&docs).unwrap();
        let manifest = Manifest {
            slug: "test-pack".into(),
            name: "Test pack".into(),
            version: "2026-12".into(),
            license: "CC0".into(),
            docs: 40,
            ..Default::default()
        };
        idx.set_meta(MANIFEST_KEY, &serde_json::to_string(&manifest).unwrap()).unwrap();
        idx.finish_pack(path, 2).unwrap();
        manifest
    }

    #[test]
    fn publishes_in_parts_and_puts_them_back_together() {
        let dir = tempfile::tempdir().unwrap();
        let pack = dir.path().join("test-pack.almanac");
        make_pack(&pack);
        let out = dir.path().join("release");
        let opts =
            ReleaseOptions { base_url: "https://example.org/r/".into(), level: 3, threads: 2, part_size: 16 * 1024 };
        let entry = release(&pack, &out, &opts, &mut |_, _| {}).unwrap();
        assert!(entry.parts.len() >= 3, "{} parts", entry.parts.len());
        assert_eq!(entry.parts[0].url, "https://example.org/r/test-pack-2026-12.almanac.zst.001");
        assert!(entry.parts.iter().all(|p| p.size <= 16 * 1024));
        assert_eq!(entry.size, std::fs::metadata(&pack).unwrap().len());

        // Any part finds the rest.
        let parts = parts_of(&out.join("test-pack-2026-12.almanac.zst.002"));
        assert_eq!(parts.len(), entry.parts.len());
        assert!(is_compressed(&parts[1]) && !is_compressed(&pack));
        for (p, info) in parts.iter().zip(&entry.parts) {
            assert_eq!(crate::pack::fetch::sha256_file(p).unwrap(), info.sha256);
        }

        let installed = dir.path().join("packs");
        let (path, m) = assemble(&parts, &installed, Some(&entry.sha256), &mut |_, _| {}).unwrap();
        assert_eq!(path, installed.join("test-pack.almanac"));
        assert_eq!(m.name, "Test pack");
        assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(&pack).unwrap());

        // A wrong checksum, a missing part or a damaged one is refused, and leaves nothing behind.
        assert!(assemble(&parts, &installed, Some("00"), &mut |_, _| {}).is_err());
        assert!(assemble(&parts[..parts.len() - 1], &installed, None, &mut |_, _| {}).is_err());
        let mut bytes = std::fs::read(&parts[1]).unwrap();
        bytes[100] ^= 0xff;
        std::fs::write(&parts[1], bytes).unwrap();
        assert!(assemble(&parts, &installed, None, &mut |_, _| {}).is_err());
        assert!(!installed.join(".incoming.almanac.part").exists());

        // Checked against the catalog: sizes, checksums, and parts missing or left over.
        let catalog = Catalog { format: 1, packs: vec![entry.clone()] };
        let fresh = release(&pack, &dir.path().join("again"), &opts, &mut |_, _| {}).unwrap();
        let again = parts_of(&dir.path().join("again/test-pack-2026-12.almanac.zst.001"));
        let found = catalog.entry_for(&again).expect("found by file name");
        let mut last = 0;
        check_parts(&again, found, &mut |done, _| last = done).unwrap();
        assert_eq!(last, fresh.download_size());
        assert!(catalog.entry_for(&[dir.path().join("other-2026-12.almanac.zst.001")]).is_none());
        let err = check_parts(&parts, found, &mut |_, _| {}).unwrap_err().to_string();
        assert!(err.contains("test-pack-2026-12.almanac.zst.002 doesn't match"), "{err}");
        let err = check_parts(&again[..again.len() - 1], found, &mut |_, _| {}).unwrap_err().to_string();
        assert!(err.contains("is missing"), "{err}");
        std::fs::write(&again[0], b"short").unwrap();
        let err = check_parts(&again, found, &mut |_, _| {}).unwrap_err().to_string();
        assert!(err.contains("unfinished"), "{err}");
        let mut more = again.clone();
        more.push(dir.path().join("again/test-pack-2026-12.almanac.zst.099"));
        let mut long = catalog.clone();
        long.packs[0].parts.truncate(1);
        long.packs[0].parts[0].size = 5;
        assert!(
            check_parts(&more, &long.packs[0], &mut |_, _| {}).unwrap_err().to_string().contains("another release")
        );

        let catalog_path = dir.path().join("catalog.json");
        let mut catalog = Catalog::load(&catalog_path).unwrap();
        catalog.put(entry.clone());
        catalog.put(entry);
        catalog.save(&catalog_path).unwrap();
        let back = Catalog::load(&catalog_path).unwrap();
        assert_eq!(back.packs.len(), 1);
        assert_eq!(back.packs[0].manifest.slug, "test-pack");
    }

    #[test]
    fn the_built_in_catalog_lists_the_published_packs() {
        let catalog = Catalog::built_in();
        assert!(catalog.packs.iter().any(|p| p.manifest.slug == "survival"));
        for p in &catalog.packs {
            assert!(!p.parts.is_empty() && p.sha256.len() == 64, "{}", p.manifest.slug);
            let first = PathBuf::from(part_name(&p.parts[0].url));
            assert_eq!(catalog.entry_for(&[first]).map(|e| &e.manifest.slug), Some(&p.manifest.slug));
        }
    }
}
