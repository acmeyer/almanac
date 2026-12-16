//! Downloading files that may be very large: resumed after interruptions, and checked against
//! their SHA-256 checksums before they are used.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use sha2::{Digest, Sha256};

/// Progress: bytes so far and the total, when known.
pub type Progress<'a> = &'a mut (dyn FnMut(u64, Option<u64>) + Send);

/// Makes sure `dest` holds the file at `url` with this checksum, downloading what's missing.
/// A partial download (`dest` + `.part`) is resumed.
pub async fn fetch(url: &str, dest: &Path, sha256: &str, progress: Progress<'_>) -> Result<()> {
    if dest.exists() {
        if verified(dest, sha256)? {
            return Ok(());
        }
        bail!("{} is there, but its checksum isn't the one expected. Delete it to download it again.", dest.display());
    }
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = part_path(dest);
    let client = reqwest::Client::builder().user_agent(concat!("Almanac/", env!("CARGO_PKG_VERSION"))).build()?;
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    let mut tries = 0;
    loop {
        match download(&client, url, &part, have, progress).await {
            Ok(()) => break,
            // Not there, or not allowed: asking again won't change that.
            Err(e) if e.downcast_ref::<Refused>().is_some() => return Err(e.context(format!("downloading {url}"))),
            Err(_) if tries < 5 => {
                tries += 1;
                let now = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
                if now > have {
                    tries = 0;
                }
                have = now;
                tokio::time::sleep(std::time::Duration::from_secs(2 * tries as u64)).await;
            }
            Err(e) => return Err(e.context(format!("downloading {url}"))),
        }
    }
    let got = tokio::task::spawn_blocking({
        let part = part.clone();
        move || sha256_file(&part)
    })
    .await??;
    if !got.eq_ignore_ascii_case(sha256) {
        std::fs::remove_file(&part).ok();
        bail!("{url} downloaded, but its checksum is {got}, not {sha256}. It was deleted; try again.");
    }
    std::fs::rename(&part, dest)?;
    mark_verified(dest, sha256)?;
    Ok(())
}

async fn download(client: &reqwest::Client, url: &str, part: &Path, have: u64, progress: Progress<'_>) -> Result<()> {
    let mut req = client.get(url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let resp = req.send().await?;
    let status = resp.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // Already complete.
        return Ok(());
    }
    if status.is_client_error() && status != reqwest::StatusCode::REQUEST_TIMEOUT && status.as_u16() != 429 {
        return Err(Refused(status).into());
    }
    if !status.is_success() {
        bail!("the server said {status}");
    }
    let resumed = status == reqwest::StatusCode::PARTIAL_CONTENT;
    let start = if resumed { have } else { 0 };
    let total = resp.content_length().map(|n| n + start);
    let mut file =
        std::fs::OpenOptions::new().create(true).append(resumed).write(true).truncate(!resumed).open(part)?;
    let mut done = start;
    progress(done, total);
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        file.write_all(&chunk)?;
        done += chunk.len() as u64;
        progress(done, total);
    }
    file.flush()?;
    if let Some(t) = total
        && done < t
    {
        bail!("the connection closed early");
    }
    Ok(())
}

/// The server answered that the file isn't there or can't be had (a 4xx status).
#[derive(Debug)]
struct Refused(reqwest::StatusCode);

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the server said {}", self.0)
    }
}

impl std::error::Error for Refused {}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

/// A note beside a checked file, so it isn't hashed again unless it changes.
fn mark_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_owned();
    s.push(".verified");
    PathBuf::from(s)
}

fn stamp(dest: &Path) -> Result<String> {
    let m = std::fs::metadata(dest)?;
    let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    Ok(format!("{} {}", m.len(), mtime))
}

fn mark_verified(dest: &Path, sha256: &str) -> Result<()> {
    std::fs::write(mark_path(dest), format!("{} {}\n", sha256.to_ascii_lowercase(), stamp(dest)?))?;
    Ok(())
}

/// Whether a file has this checksum (checked once, then remembered while it's unchanged).
pub fn verified(dest: &Path, sha256: &str) -> Result<bool> {
    let want = format!("{} {}", sha256.to_ascii_lowercase(), stamp(dest)?);
    if std::fs::read_to_string(mark_path(dest)).is_ok_and(|s| s.trim() == want) {
        return Ok(true);
    }
    let ok = sha256_file(dest)?.eq_ignore_ascii_case(sha256);
    if ok {
        mark_verified(dest, sha256)?;
    }
    Ok(ok)
}

pub fn sha256_file(path: &Path) -> Result<String> {
    sha256_file_with_progress(path, &mut |_| {})
}

/// [`sha256_file`], telling `progress` how many bytes it has read so far.
pub fn sha256_file_with_progress(path: &Path, progress: &mut dyn FnMut(u64)) -> Result<String> {
    let mut f = std::fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    Ok(hex::encode(h.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_and_remembers_checksums() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.txt");
        std::fs::write(&f, b"hello").unwrap();
        let sum = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert_eq!(sha256_file(&f).unwrap(), sum);
        assert!(verified(&f, sum).unwrap());
        assert!(mark_path(&f).exists());
        assert!(!verified(&f, &"0".repeat(64)).unwrap());
        // A file already in place with the right checksum isn't downloaded again.
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(fetch("http://127.0.0.1:9/never", &f, sum, &mut |_, _| {})).unwrap();
        assert!(rt.block_on(fetch("http://127.0.0.1:9/never", &f, &"1".repeat(64), &mut |_, _| {})).is_err());
    }
}
