//! Reading Kiwix ZIM archives: one file holding a whole website (Wikipedia, say), its pages
//! compressed together in clusters. Format: <https://wiki.openzim.org/wiki/ZIM_file_format>.
//!
//! An archive has a directory of entries sorted by namespace and path. Each entry is either a
//! blob (a page, an image, metadata) in a cluster or a redirect to another entry. Pages live in
//! namespace `C` (or `A` in archives made before 2021), metadata such as the title and license
//! in `M`.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

const MAGIC: u32 = 72_173_914;
const REDIRECT: u16 = 0xffff;
/// Old entry kinds with no content (link targets, deleted entries).
const NO_CONTENT: [u16; 2] = [0xfffe, 0xfffd];
/// A cluster bigger than this (uncompressed) is refused rather than read into memory.
const MAX_CLUSTER: usize = 1 << 30;

pub struct Zim {
    file: File,
    path: PathBuf,
    len: u64,
    minor: u16,
    entry_count: u32,
    main_page: Option<u32>,
    mimes: Vec<String>,
    path_ptrs: Vec<u64>,
    cluster_ptrs: Vec<u64>,
    /// Where each cluster's bytes end, by cluster number.
    cluster_ends: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Blob { mime: u16, cluster: u32, blob: u32 },
    Redirect(u32),
    None,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub index: u32,
    pub namespace: char,
    pub path: String,
    /// The entry's title, or its path when the archive gives none.
    pub title: String,
    pub target: Target,
}

/// A cluster's blobs, uncompressed.
pub struct Cluster {
    data: Vec<u8>,
    wide: bool,
}

impl Cluster {
    fn offset(&self, i: usize) -> Option<usize> {
        let size = if self.wide { 8 } else { 4 };
        let b = self.data.get(i * size..(i + 1) * size)?;
        Some(if self.wide { u64::from_le_bytes(b.try_into().ok()?) as usize } else { u32_at(b, 0) as usize })
    }

    pub fn blob_count(&self) -> usize {
        let size = if self.wide { 8 } else { 4 };
        self.offset(0).map_or(0, |first| (first / size).saturating_sub(1))
    }

    pub fn blob(&self, i: usize) -> Option<&[u8]> {
        if i >= self.blob_count() {
            return None;
        }
        let (start, end) = (self.offset(i)?, self.offset(i + 1)?);
        self.data.get(start..end)
    }
}

impl Zim {
    pub fn open(path: &Path) -> Result<Zim> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let len = file.metadata()?.len();
        let mut h = [0u8; 80];
        read_at(&file, &mut h, 0).context("reading the ZIM header")?;
        if u32_at(&h, 0) != MAGIC {
            bail!("{} isn't a ZIM file", path.display());
        }
        let major = u16::from_le_bytes([h[4], h[5]]);
        if !(5..=6).contains(&major) {
            bail!("{} is ZIM version {major}, which Almanac can't read", path.display());
        }
        let minor = u16::from_le_bytes([h[6], h[7]]);
        let entry_count = u32_at(&h, 24);
        let cluster_count = u32_at(&h, 28);
        let (path_ptr_pos, title_ptr_pos, cluster_ptr_pos, mime_list_pos) =
            (u64_at(&h, 32), u64_at(&h, 40), u64_at(&h, 48), u64_at(&h, 56));
        let main_page = Some(u32_at(&h, 64)).filter(|&m| m != u32::MAX);
        let checksum_pos = u64_at(&h, 72);
        for (what, pos, size) in [
            ("entry list", path_ptr_pos, entry_count as u64 * 8),
            ("cluster list", cluster_ptr_pos, cluster_count as u64 * 8),
        ] {
            if pos.checked_add(size).is_none_or(|end| end > len) {
                bail!("{} is cut short or damaged (its {what} runs past the end)", path.display());
            }
        }

        let mut mime_bytes = vec![0u8; (len - mime_list_pos.min(len)).min(64 * 1024) as usize];
        read_at(&file, &mut mime_bytes, mime_list_pos)?;
        let mut mimes = Vec::new();
        for m in mime_bytes.split(|&b| b == 0) {
            if m.is_empty() {
                break;
            }
            mimes.push(String::from_utf8_lossy(m).into_owned());
        }

        let path_ptrs = read_u64s(&file, path_ptr_pos, entry_count as usize)?;
        let cluster_ptrs = read_u64s(&file, cluster_ptr_pos, cluster_count as usize)?;
        // A compressed cluster ends at the latest where the next thing in the file starts: another
        // cluster, a list, the directory entries or the checksum. (Not the title list: archives
        // since 2021 point that into a cluster.)
        let _ = title_ptr_pos;
        let mut bounds: Vec<u64> = cluster_ptrs.clone();
        bounds.extend([path_ptr_pos, cluster_ptr_pos, mime_list_pos, len]);
        if checksum_pos > 0 {
            bounds.push(checksum_pos);
        }
        if let Some(&first_dirent) = path_ptrs.iter().min() {
            bounds.push(first_dirent);
        }
        bounds.sort_unstable();
        let cluster_ends = cluster_ptrs
            .iter()
            .map(|&start| {
                let i = bounds.partition_point(|&b| b <= start);
                bounds.get(i).copied().unwrap_or(len)
            })
            .collect();
        Ok(Zim {
            file,
            path: path.to_owned(),
            len,
            minor,
            entry_count,
            main_page,
            mimes,
            path_ptrs,
            cluster_ptrs,
            cluster_ends,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn entry_count(&self) -> u32 {
        self.entry_count
    }

    /// The namespace pages are kept in: `C`, or `A` in archives made before 2021.
    pub fn content_namespace(&self) -> char {
        if self.minor >= 1 { 'C' } else { 'A' }
    }

    pub fn mime(&self, mime: u16) -> &str {
        self.mimes.get(mime as usize).map_or("", String::as_str)
    }

    /// The entry with this index (entries are numbered in namespace-and-path order).
    pub fn entry(&self, index: u32) -> Result<Entry> {
        let pos = *self.path_ptrs.get(index as usize).context("no such entry")?;
        let mut buf = vec![0u8; (self.len.saturating_sub(pos)).min(2048) as usize];
        read_at(&self.file, &mut buf, pos)?;
        loop {
            match parse_entry(index, &buf) {
                Some(e) => return Ok(e),
                // A very long path or title: read more.
                None if buf.len() < 65536 && (pos + buf.len() as u64) < self.len => {
                    buf = vec![0u8; (self.len - pos).min(buf.len() as u64 * 8) as usize];
                    read_at(&self.file, &mut buf, pos)?;
                }
                None => bail!("entry {index} of {} is damaged", self.path.display()),
            }
        }
    }

    /// Finds an entry by namespace and path.
    pub fn find(&self, namespace: char, path: &str) -> Result<Option<Entry>> {
        let want = (namespace as u8, path.as_bytes());
        let (mut lo, mut hi) = (0u32, self.entry_count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let e = self.entry(mid)?;
            let mut ns = [0u8; 4];
            let have = (e.namespace.encode_utf8(&mut ns).as_bytes()[0], e.path.as_bytes());
            match have.cmp(&want) {
                std::cmp::Ordering::Equal => return Ok(Some(e)),
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
            }
        }
        Ok(None)
    }

    pub fn cluster(&self, n: u32) -> Result<Cluster> {
        let damaged = || anyhow::anyhow!("cluster {n} of {} is damaged", self.path.display());
        let start = *self.cluster_ptrs.get(n as usize).context("no such cluster")?;
        let mut info = [0u8; 1];
        read_at(&self.file, &mut info, start)?;
        let (info, wide) = (info[0], info[0] & 0x10 != 0);
        if info & 0x0f <= 1 {
            // Uncompressed: its offset table says how long it is.
            let size = if wide { 8 } else { 4 };
            let mut first = [0u8; 8];
            read_at(&self.file, &mut first[..size], start + 1)?;
            let first = u64::from_le_bytes(first) as usize;
            if first < size || first > MAX_CLUSTER {
                return Err(damaged());
            }
            let mut table = vec![0u8; first];
            read_at(&self.file, &mut table, start + 1)?;
            let last = Cluster { data: table, wide }.offset(first / size - 1).ok_or_else(damaged)?;
            if last < first || last > MAX_CLUSTER {
                return Err(damaged());
            }
            let mut data = vec![0u8; last];
            read_at(&self.file, &mut data, start + 1)?;
            return Ok(Cluster { data, wide });
        }
        let end = self.cluster_ends[n as usize];
        let size = end.saturating_sub(start) as usize;
        if !(2..=MAX_CLUSTER).contains(&size) {
            return Err(damaged());
        }
        let mut raw = vec![0u8; size];
        read_at(&self.file, &mut raw, start)?;
        let body = &raw[1..];
        let data = match info & 0x0f {
            4 => {
                let mut r = lzma_rust2::XzReader::new(body, false);
                read_capped(&mut r)?
            }
            5 => {
                let mut r = zstd::stream::read::Decoder::with_buffer(body)?.single_frame();
                read_capped(&mut r)?
            }
            c => bail!("{} uses an old compression (type {c}) that Almanac can't read", self.path.display()),
        };
        Ok(Cluster { data, wide })
    }

    /// An entry's content, following redirects.
    pub fn content(&self, entry: &Entry) -> Result<(String, Vec<u8>)> {
        let mut e = entry.clone();
        for _ in 0..8 {
            match e.target {
                Target::Blob { mime, cluster, blob } => {
                    let c = self.cluster(cluster)?;
                    let bytes = c.blob(blob as usize).context("a page's content is missing")?;
                    return Ok((self.mime(mime).to_owned(), bytes.to_vec()));
                }
                Target::Redirect(to) => e = self.entry(to)?,
                Target::None => bail!("{} has no content", e.path),
            }
        }
        bail!("{} redirects in a loop", entry.path)
    }

    /// A metadata value (`Title`, `Description`, `Language`, `Creator`, `Publisher`, `Date`,
    /// `Source`, `License`, `Name`, `Flavour`...).
    pub fn metadata(&self, key: &str) -> Result<Option<String>> {
        let Some(e) = self.find('M', key)? else { return Ok(None) };
        let (_, bytes) = self.content(&e)?;
        let s = String::from_utf8_lossy(&bytes).trim().to_owned();
        Ok((!s.is_empty()).then_some(s))
    }

    /// The main page's entry, if the archive names one.
    pub fn main_page(&self) -> Result<Option<Entry>> {
        self.main_page.map(|i| self.entry(i)).transpose()
    }

    /// The entries the archive marks as articles (its "front articles"), by index, when it lists
    /// them. Archives made before 2021 don't; their articles are the HTML pages in `A`.
    pub fn front_articles(&self) -> Result<Option<Vec<u32>>> {
        let Some(e) = self.find('X', "listing/titleOrdered/v1")? else { return Ok(None) };
        let (_, bytes) = self.content(&e)?;
        Ok(Some(bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()))
    }
}

fn parse_entry(index: u32, b: &[u8]) -> Option<Entry> {
    if b.len() < 8 {
        return None;
    }
    let mime = u16::from_le_bytes([b[0], b[1]]);
    let namespace = b[3] as char;
    let (target, rest) = if mime == REDIRECT {
        (Target::Redirect(u32_at(b.get(8..12)?, 0)), b.get(12..)?)
    } else if NO_CONTENT.contains(&mime) {
        (Target::None, &b[8..])
    } else {
        (Target::Blob { mime, cluster: u32_at(b.get(8..12)?, 0), blob: u32_at(b.get(12..16)?, 0) }, b.get(16..)?)
    };
    let path_end = rest.iter().position(|&c| c == 0)?;
    let title_end = rest[path_end + 1..].iter().position(|&c| c == 0)?;
    let path = String::from_utf8_lossy(&rest[..path_end]).into_owned();
    let title = String::from_utf8_lossy(&rest[path_end + 1..path_end + 1 + title_end]).into_owned();
    let title = if title.is_empty() { path.clone() } else { title };
    Some(Entry { index, namespace, path, title, target })
}

fn read_capped(r: &mut impl Read) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    r.take(MAX_CLUSTER as u64 + 1).read_to_end(&mut out).context("decompressing a cluster")?;
    if out.len() > MAX_CLUSTER {
        bail!("a cluster is too big to read");
    }
    Ok(out)
}

fn read_u64s(file: &File, pos: u64, n: usize) -> Result<Vec<u64>> {
    let mut buf = vec![0u8; n * 8];
    read_at(file, &mut buf, pos)?;
    Ok(buf.as_chunks::<8>().0.iter().map(|c| u64::from_le_bytes(*c)).collect())
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().unwrap())
}

/// Reads exactly `buf.len()` bytes at `offset`, without moving a shared file position, so
/// several threads can read one archive.
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.read_exact_at(buf, offset)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut done = 0;
        while done < buf.len() {
            let n = file.seek_read(&mut buf[done..], offset + done as u64)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(())
    }
}

/// Writes small ZIM archives, for tests here and in the pack builder.
#[cfg(test)]
pub(crate) mod write {
    use std::path::Path;

    pub struct Item<'a> {
        pub namespace: char,
        pub path: &'a str,
        pub title: &'a str,
        pub mime: &'a str,
        pub content: &'a [u8],
        /// Makes this entry a redirect to the item with this path (same namespace).
        pub redirect: Option<&'a str>,
    }

    /// Writes an archive in the new (2021) layout with one zstd cluster, or the old layout
    /// (namespace `A`, no article listing) with an uncompressed one.
    pub fn archive(path: &Path, items: &[Item<'_>], new_layout: bool, front: &[&str]) {
        let mut items: Vec<&Item<'_>> = items.iter().collect();
        items.sort_by(|a, b| (a.namespace as u8, a.path).cmp(&(b.namespace as u8, b.path)));
        let mut mimes: Vec<&str> = Vec::new();
        for it in &items {
            if it.redirect.is_none() && !mimes.contains(&it.mime) {
                mimes.push(it.mime);
            }
        }
        // Blobs, in item order; the listing of front articles goes in as an X entry.
        let index_of = |ns: char, p: &str| items.iter().position(|i| i.namespace == ns && i.path == p).unwrap() as u32;
        let listing: Vec<u8> = front.iter().flat_map(|p| index_of('C', p).to_le_bytes()).collect();
        let mut blobs: Vec<Vec<u8>> = Vec::new();
        let mut blob_of = Vec::new();
        for it in &items {
            if it.redirect.is_some() {
                blob_of.push(None);
            } else if it.namespace == 'X' && it.path == "listing/titleOrdered/v1" {
                blob_of.push(Some(blobs.len()));
                blobs.push(listing.clone());
            } else {
                blob_of.push(Some(blobs.len()));
                blobs.push(it.content.to_vec());
            }
        }
        let mut cluster = Vec::new();
        let mut off = (blobs.len() as u32 + 1) * 4;
        for b in &blobs {
            cluster.extend(off.to_le_bytes());
            off += b.len() as u32;
        }
        cluster.extend(off.to_le_bytes());
        for b in &blobs {
            cluster.extend(b);
        }
        let cluster = if new_layout {
            let mut c = vec![5u8];
            c.extend(zstd::encode_all(&cluster[..], 3).unwrap());
            c
        } else {
            let mut c = vec![1u8];
            c.extend(cluster);
            c
        };

        let mut mime_list = Vec::new();
        for m in &mimes {
            mime_list.extend(m.as_bytes());
            mime_list.push(0);
        }
        mime_list.push(0);
        let mut dirents = Vec::new();
        let mut dirent_offsets = Vec::new();
        let header_len = 80u64;
        let mime_pos = header_len;
        let dirent_base = mime_pos + mime_list.len() as u64;
        for (i, it) in items.iter().enumerate() {
            dirent_offsets.push(dirent_base + dirents.len() as u64);
            match it.redirect {
                Some(to) => {
                    dirents.extend(0xffffu16.to_le_bytes());
                    dirents.extend([0u8, it.namespace as u8]);
                    dirents.extend(0u32.to_le_bytes());
                    dirents.extend(index_of(it.namespace, to).to_le_bytes());
                }
                None => {
                    let m = mimes.iter().position(|m| *m == it.mime).unwrap() as u16;
                    dirents.extend(m.to_le_bytes());
                    dirents.extend([0u8, it.namespace as u8]);
                    dirents.extend(0u32.to_le_bytes());
                    dirents.extend(0u32.to_le_bytes());
                    dirents.extend((blob_of[i].unwrap() as u32).to_le_bytes());
                }
            }
            dirents.extend(it.path.as_bytes());
            dirents.push(0);
            if it.title != it.path {
                dirents.extend(it.title.as_bytes());
            }
            dirents.push(0);
        }
        let path_ptr_pos = dirent_base + dirents.len() as u64;
        let title_ptr_pos = path_ptr_pos + items.len() as u64 * 8;
        let cluster_ptr_pos = title_ptr_pos + items.len() as u64 * 4;
        let cluster_pos = cluster_ptr_pos + 8;
        let checksum_pos = cluster_pos + cluster.len() as u64;

        let mut out = Vec::new();
        out.extend(super::MAGIC.to_le_bytes());
        out.extend(6u16.to_le_bytes());
        out.extend((if new_layout { 1u16 } else { 0 }).to_le_bytes());
        out.extend([7u8; 16]);
        out.extend((items.len() as u32).to_le_bytes());
        out.extend(1u32.to_le_bytes());
        out.extend(path_ptr_pos.to_le_bytes());
        out.extend(title_ptr_pos.to_le_bytes());
        out.extend(cluster_ptr_pos.to_le_bytes());
        out.extend(mime_pos.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend(u32::MAX.to_le_bytes());
        out.extend(checksum_pos.to_le_bytes());
        out.extend(mime_list);
        out.extend(dirents);
        for o in dirent_offsets {
            out.extend(o.to_le_bytes());
        }
        for i in 0..items.len() as u32 {
            out.extend(i.to_le_bytes());
        }
        out.extend(cluster_pos.to_le_bytes());
        out.extend(cluster);
        out.extend([0u8; 16]);
        std::fs::write(path, out).unwrap();
    }

    pub fn page<'a>(path: &'a str, title: &'a str, html: &'a str) -> Item<'a> {
        Item { namespace: 'C', path, title, mime: "text/html", content: html.as_bytes(), redirect: None }
    }

    pub fn meta<'a>(key: &'a str, value: &'a str) -> Item<'a> {
        Item { namespace: 'M', path: key, title: key, mime: "text/plain", content: value.as_bytes(), redirect: None }
    }
}

#[cfg(test)]
mod tests {
    use super::write::{Item, archive, meta, page};
    use super::*;

    #[test]
    fn reads_entries_metadata_and_pages() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.zim");
        let listing = Item {
            namespace: 'X',
            path: "listing/titleOrdered/v1",
            title: "",
            mime: "application/octet-stream+zimlisting",
            content: b"",
            redirect: None,
        };
        let redirect = Item { redirect: Some("Water"), ..page("H2O", "H2O", "") };
        archive(
            &path,
            &[
                page("Water", "Water", "<h1>Water</h1><p>Boil it.</p>"),
                page("Fire", "Fire", "<p>Keep it small.</p>"),
                Item { mime: "text/css", ..page("style.css", "style.css", "p{}") },
                redirect,
                meta("Title", "Test archive"),
                meta("License", "CC BY-SA 4.0"),
                listing,
            ],
            true,
            &["Fire", "Water"],
        );
        let z = Zim::open(&path).unwrap();
        assert_eq!(z.content_namespace(), 'C');
        assert_eq!(z.metadata("Title").unwrap().as_deref(), Some("Test archive"));
        assert_eq!(z.metadata("License").unwrap().as_deref(), Some("CC BY-SA 4.0"));
        assert_eq!(z.metadata("Creator").unwrap(), None);
        let water = z.find('C', "Water").unwrap().unwrap();
        let (mime, html) = z.content(&water).unwrap();
        assert_eq!(mime, "text/html");
        assert!(String::from_utf8(html).unwrap().contains("Boil it"));
        let h2o = z.find('C', "H2O").unwrap().unwrap();
        assert!(matches!(h2o.target, Target::Redirect(_)));
        assert!(String::from_utf8(z.content(&h2o).unwrap().1).unwrap().contains("Boil it"));
        let front: Vec<String> =
            z.front_articles().unwrap().unwrap().into_iter().map(|i| z.entry(i).unwrap().path).collect();
        assert_eq!(front, ["Fire", "Water"]);
        assert!(z.find('C', "Nope").unwrap().is_none());
    }

    #[test]
    fn reads_the_old_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.zim");
        let a = Item { namespace: 'A', ..page("Knots", "Knots", "<p>Bowline.</p>") };
        archive(&path, &[a, meta("Title", "Old")], false, &[]);
        let z = Zim::open(&path).unwrap();
        assert_eq!(z.content_namespace(), 'A');
        assert!(z.front_articles().unwrap().is_none());
        let e = z.find('A', "Knots").unwrap().unwrap();
        assert_eq!(z.content(&e).unwrap().1, b"<p>Bowline.</p>");
    }

    #[test]
    fn refuses_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.zim");
        std::fs::write(&path, vec![1u8; 200]).unwrap();
        assert!(Zim::open(&path).is_err());
    }
}
