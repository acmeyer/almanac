//! `memory.md`: short notes about the person, one per line, shown to the model in every chat.

use std::path::Path;

use anyhow::Result;

use crate::fsutil;

/// The notes, without the heading and explanation.
pub fn notes(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("- ").or_else(|| l.trim().strip_prefix("* ")))
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Adds a note unless it's already there. Returns whether it was added.
pub fn remember(path: &Path, note: &str) -> Result<bool> {
    let note = note.trim().trim_start_matches("- ").replace('\n', " ");
    if note.is_empty() || notes(path).iter().any(|n| n.eq_ignore_ascii_case(&note)) {
        return Ok(false);
    }
    let mut text = std::fs::read_to_string(path).unwrap_or_else(|_| crate::workspace::MEMORY_TEMPLATE.to_owned());
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("- {note}\n"));
    fsutil::write_atomic(path, text.as_bytes())?;
    Ok(true)
}

/// Removes notes matching `note`: the same text, or containing it. Returns the notes removed.
pub fn forget(path: &Path, note: &str) -> Result<Vec<String>> {
    let want = note.trim().trim_start_matches("- ").to_lowercase();
    if want.is_empty() {
        return Ok(Vec::new());
    }
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let exact = notes(path).iter().any(|n| n.to_lowercase() == want);
    let mut removed = Vec::new();
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| {
            let Some(n) = l.trim().strip_prefix("- ").or_else(|| l.trim().strip_prefix("* ")) else { return true };
            let n_lower = n.trim().to_lowercase();
            let hit = if exact { n_lower == want } else { n_lower.contains(&want) };
            if hit {
                removed.push(n.trim().to_owned());
            }
            !hit
        })
        .collect();
    if !removed.is_empty() {
        fsutil::write_atomic(path, (kept.join("\n") + "\n").as_bytes())?;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("memory.md");
        std::fs::write(&p, crate::workspace::MEMORY_TEMPLATE).unwrap();
        assert!(remember(&p, "Has two cats.").unwrap());
        assert!(!remember(&p, "has two cats.").unwrap());
        assert!(remember(&p, "Lives in Austin, Texas.").unwrap());
        assert_eq!(notes(&p), vec!["Has two cats.", "Lives in Austin, Texas."]);
        assert_eq!(forget(&p, "Austin").unwrap(), vec!["Lives in Austin, Texas."]);
        assert_eq!(notes(&p), vec!["Has two cats."]);
        assert!(std::fs::read_to_string(&p).unwrap().starts_with("# Memory"));
    }
}
