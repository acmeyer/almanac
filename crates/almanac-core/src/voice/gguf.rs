//! Reading a few true-or-false keys from a GGUF file's metadata, without loading the model.

use std::io::{BufReader, Read, Seek};
use std::path::Path;

use anyhow::{Result, bail};

/// The value of each of `keys` that's a boolean in the file's metadata, in the same order
/// (false when missing). Reads only the header; skips everything else.
pub fn flags(path: &Path, keys: &[&str]) -> Result<Vec<bool>> {
    let mut r = BufReader::new(std::fs::File::open(path)?);
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != b"GGUF" {
        bail!("{} isn't a GGUF file", path.display());
    }
    let version = u32_(&mut r)?;
    if version < 2 {
        bail!("{} is an old GGUF version ({version})", path.display());
    }
    let _tensors = u64_(&mut r)?;
    let count = u64_(&mut r)?;
    let mut found = vec![false; keys.len()];
    // Real models have a few hundred keys; a huge count is a broken file.
    for _ in 0..count.min(100_000) {
        let key = string(&mut r)?;
        let kind = u32_(&mut r)?;
        match keys.iter().position(|k| *k == key) {
            Some(i) if kind == BOOL => found[i] = byte(&mut r)? != 0,
            _ => skip(&mut r, kind)?,
        }
    }
    Ok(found)
}

const BOOL: u32 = 7;
const STRING: u32 = 8;
const ARRAY: u32 = 9;

fn byte(r: &mut impl Read) -> Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}

fn u32_(r: &mut impl Read) -> Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn u64_(r: &mut impl Read) -> Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

fn string(r: &mut (impl Read + Seek)) -> Result<String> {
    let len = u64_(r)?;
    if len > 1 << 16 {
        // Not a key this reader looks for: skip it.
        r.seek_relative(len as i64)?;
        return Ok(String::new());
    }
    let mut b = vec![0u8; len as usize];
    r.read_exact(&mut b)?;
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Bytes of one value of a fixed-size type.
fn width(kind: u32) -> Option<i64> {
    match kind {
        0 | 1 | BOOL => Some(1),
        2 | 3 => Some(2),
        4..=6 => Some(4),
        10..=12 => Some(8),
        _ => None,
    }
}

fn skip(r: &mut (impl Read + Seek), kind: u32) -> Result<()> {
    if let Some(w) = width(kind) {
        r.seek_relative(w)?;
        return Ok(());
    }
    match kind {
        STRING => {
            let len = u64_(r)?;
            r.seek_relative(i64::try_from(len)?)?;
        }
        ARRAY => {
            let inner = u32_(r)?;
            let n = u64_(r)?;
            match width(inner) {
                Some(w) => {
                    r.seek_relative(w.checked_mul(i64::try_from(n)?).ok_or_else(|| anyhow::anyhow!("bad array"))?)?
                }
                None if inner == STRING => {
                    for _ in 0..n {
                        let len = u64_(r)?;
                        r.seek_relative(i64::try_from(len)?)?;
                    }
                }
                None => bail!("unexpected array type {inner} in a GGUF file"),
            }
        }
        _ => bail!("unexpected value type {kind} in a GGUF file"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_str(b: &mut Vec<u8>, s: &str) {
        b.extend_from_slice(&(s.len() as u64).to_le_bytes());
        b.extend_from_slice(s.as_bytes());
    }

    #[test]
    fn reads_flags_past_other_keys() {
        let mut b = b"GGUF".to_vec();
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes());
        b.extend_from_slice(&4u64.to_le_bytes());
        put_str(&mut b, "general.architecture");
        b.extend_from_slice(&STRING.to_le_bytes());
        put_str(&mut b, "clip");
        put_str(&mut b, "tokens");
        b.extend_from_slice(&ARRAY.to_le_bytes());
        b.extend_from_slice(&STRING.to_le_bytes());
        b.extend_from_slice(&2u64.to_le_bytes());
        put_str(&mut b, "a");
        put_str(&mut b, "bc");
        put_str(&mut b, "clip.audio.block_count");
        b.extend_from_slice(&4u32.to_le_bytes());
        b.extend_from_slice(&18u32.to_le_bytes());
        put_str(&mut b, "clip.has_audio_encoder");
        b.extend_from_slice(&BOOL.to_le_bytes());
        b.push(1);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mmproj.gguf");
        std::fs::write(&path, &b).unwrap();
        assert_eq!(flags(&path, &["clip.has_audio_encoder", "clip.has_gen_audio_encoder"]).unwrap(), [true, false]);
        std::fs::write(&path, b"nope").unwrap();
        assert!(flags(&path, &["x"]).is_err());
    }
}
