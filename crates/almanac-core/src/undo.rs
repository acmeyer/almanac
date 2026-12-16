//! Undo for the assistant's file changes. Before it writes or edits a file, the old contents are
//! kept in `.almanac/undo/`, for changes recorded in the journal.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::fsutil;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Change {
    pub id: u64,
    pub time: String,
    pub chat: String,
    pub path: PathBuf,
    /// Hash of the contents before, or None if the file didn't exist.
    pub before: Option<String>,
    pub after: String,
    #[serde(default)]
    pub undone: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(untagged)]
enum Entry {
    Change(Change),
    Undone { undone_id: u64 },
}

pub struct Undo {
    dir: PathBuf,
}

impl Undo {
    pub fn new(state_dir: &Path) -> Undo {
        Undo { dir: state_dir.join("undo") }
    }

    fn journal(&self) -> PathBuf {
        self.dir.join("journal.jsonl")
    }

    fn blob(&self, hash: &str) -> PathBuf {
        self.dir.join("blobs").join(hash)
    }

    fn keep(&self, bytes: &[u8]) -> Result<String> {
        let hash = fsutil::sha256_hex(bytes);
        let path = self.blob(&hash);
        if !path.exists() {
            fsutil::write_atomic(&path, bytes)?;
        }
        Ok(hash)
    }

    // Separate lock so reads of the journal also work on Windows. Hold it from ID
    // allocation through append, including across separate desktop and CLI processes.
    fn lock(&self) -> Result<std::fs::File> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("journal.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn open_journal(&self) -> Result<std::fs::File> {
        std::fs::create_dir_all(&self.dir)?;
        use std::io::{Read, Seek, SeekFrom};
        let mut f = std::fs::OpenOptions::new().create(true).read(true).append(true).open(self.journal())?;
        // A torn last entry must not swallow the next complete record.
        if f.metadata()?.len() > 0 {
            f.seek(SeekFrom::End(-1))?;
            let mut last = [0];
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                f.write_all(b"\n")?;
            }
        }
        Ok(f)
    }

    fn append(&self, entry: &Entry) -> Result<()> {
        let mut f = self.open_journal()?;
        writeln!(f, "{}", serde_json::to_string(entry)?)?;
        Ok(())
    }

    /// Notes a change: `before` is the old contents (None for a new file), `after` the new.
    /// Pass the canonical target from `fsutil::resolve` so Undo can verify the opened file against it.
    pub fn record(&self, chat: &str, path: &Path, before: Option<&[u8]>, after: &[u8]) -> Result<Change> {
        let _lock = self.lock()?;
        let change = self.prepare(chat, path, before, after)?;
        self.append(&Entry::Change(change.clone()))?;
        Ok(change)
    }

    /// Save both copies and check the journal before replacing the user's file.
    /// Pass the canonical path returned by `Access::check_write` for this operation.
    pub(crate) fn write_file(
        &self,
        chat: &str,
        path: &Path,
        before: Option<&[u8]>,
        after: &[u8],
    ) -> Result<Option<u64>> {
        let _lock = self.lock()?;
        let change = self.prepare(chat, path, before, after)?;
        let entry = serde_json::to_string(&Entry::Change(change.clone()))? + "\n";
        let mut journal = self.open_journal()?;
        fsutil::write_atomic(path, after)?;
        Ok(journal.write_all(entry.as_bytes()).ok().map(|()| change.id))
    }

    fn prepare(&self, chat: &str, path: &Path, before: Option<&[u8]>, after: &[u8]) -> Result<Change> {
        let before = before.map(|b| self.keep(b)).transpose()?;
        let after = self.keep(after)?;
        let id = self.all()?.last().map_or(1, |c| c.id + 1);
        Ok(Change {
            id,
            time: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            chat: chat.to_owned(),
            path: path.to_owned(),
            before,
            after,
            undone: false,
        })
    }

    /// Every change, oldest first.
    pub fn all(&self) -> Result<Vec<Change>> {
        let text = match std::fs::read(self.journal()) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e).context("reading the undo journal"),
        };
        let mut changes: Vec<Change> = Vec::new();
        for line in text.split(|&b| b == b'\n') {
            match serde_json::from_slice::<Entry>(line) {
                Ok(Entry::Change(c)) => changes.push(c),
                Ok(Entry::Undone { undone_id }) => {
                    if let Some(c) = changes.iter_mut().find(|c| c.id == undone_id) {
                        c.undone = true;
                    }
                }
                Err(_) => continue,
            }
        }
        Ok(changes)
    }

    /// The most recent change not yet undone (in one chat, if given).
    pub fn last(&self, chat: Option<&str>) -> Result<Option<Change>> {
        Ok(self.all()?.into_iter().rev().find(|c| !c.undone && chat.is_none_or(|id| c.chat == id)))
    }

    /// Puts a file back as it was before a change. Refuses if the file has changed since.
    pub fn undo(&self, id: u64) -> Result<Change> {
        let _lock = self.lock()?;
        let change = self.all()?.into_iter().find(|c| c.id == id).context("no change with that number")?;
        if change.undone {
            bail!("that change was already undone");
        }
        let current = fsutil::read_regular_file(&change.path)
            .with_context(|| format!("reading {} for undo", fsutil::display(&change.path)))?;
        if fsutil::sha256_hex(&current) != change.after {
            bail!("{} has changed since, so undoing would lose those changes", fsutil::display(&change.path));
        }
        match &change.before {
            Some(hash) => {
                let old = std::fs::read(self.blob(hash)).context("the saved copy is missing")?;
                fsutil::write_atomic(&change.path, &old)?;
            }
            None => std::fs::remove_file(&change.path)?,
        }
        self.append(&Entry::Undone { undone_id: id })?;
        Ok(change)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_workspace() -> (tempfile::TempDir, PathBuf, Undo) {
        let dir = tempfile::tempdir().unwrap();
        // Like check_write, expand any Windows short names in the temporary path.
        let root = dunce::canonicalize(dir.path()).unwrap();
        let undo = Undo::new(&root);
        (dir, root, undo)
    }

    #[test]
    fn undoes_writes_and_creations() {
        let (_dir, root, undo) = test_workspace();
        let f = root.join("a.txt");
        std::fs::write(&f, "one").unwrap();
        undo.record("c1", &f, Some(b"one"), b"two").unwrap();
        std::fs::write(&f, "two").unwrap();
        let g = root.join("new.txt");
        undo.record("c1", &g, None, b"new").unwrap();
        std::fs::write(&g, "new").unwrap();

        let last = undo.last(Some("c1")).unwrap().unwrap();
        assert_eq!(last.path, g);
        undo.undo(last.id).unwrap();
        assert!(!g.exists());
        let last = undo.last(None).unwrap().unwrap();
        std::fs::write(&f, "edited by hand").unwrap();
        assert!(undo.undo(last.id).is_err());
        std::fs::write(&f, "two").unwrap();
        undo.undo(last.id).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "one");
        assert!(undo.last(None).unwrap().is_none());
    }

    #[test]
    fn a_failed_read_is_distinct_from_a_content_change() {
        let (_dir, root, undo) = test_workspace();
        let file = root.join("note.txt");
        let change = undo.record("chat", &file, None, b"saved").unwrap();
        let missing = undo.undo(change.id).unwrap_err();
        assert!(missing.to_string().contains("for undo"), "{missing:#}");
        std::fs::write(&file, "new contents").unwrap();
        let changed = undo.undo(change.id).unwrap_err();
        assert!(changed.to_string().contains("has changed since"), "{changed:#}");
        assert_eq!(std::fs::read(&file).unwrap(), b"new contents");
        assert_eq!(undo.last(None).unwrap().unwrap().id, change.id);
    }

    #[test]
    fn unavailable_undo_storage_leaves_original_file_alone() {
        for blocked in ["blobs", "journal.jsonl"] {
            let (_dir, root, undo) = test_workspace();
            let file = root.join("file.txt");
            std::fs::write(&file, "original").unwrap();
            std::fs::create_dir_all(&undo.dir).unwrap();
            if blocked == "blobs" {
                std::fs::write(undo.dir.join(blocked), "blocked").unwrap();
            } else {
                std::fs::create_dir(undo.journal()).unwrap();
            }
            assert!(undo.write_file("c", &file, Some(b"original"), b"replacement").is_err());
            assert_eq!(std::fs::read_to_string(file).unwrap(), "original");
        }
    }

    #[test]
    fn cannot_replace_a_file_if_journal_is_readable_but_not_appendable() {
        let (_dir, root, undo) = test_workspace();
        let file = root.join("file.txt");
        std::fs::write(&file, "original").unwrap();
        std::fs::create_dir_all(&undo.dir).unwrap();
        std::fs::write(undo.journal(), "").unwrap();
        let old = std::fs::metadata(undo.journal()).unwrap().permissions();
        let mut perms = old.clone();
        perms.set_readonly(true);
        std::fs::set_permissions(undo.journal(), perms).unwrap();
        assert!(undo.all().unwrap().is_empty());
        // A privileged test runner may still be allowed to append.
        if std::fs::OpenOptions::new().append(true).open(undo.journal()).is_err() {
            assert!(undo.write_file("c", &file, Some(b"original"), b"new").is_err());
            assert_eq!(std::fs::read_to_string(file).unwrap(), "original");
        }
        std::fs::set_permissions(undo.journal(), old).unwrap();
    }

    #[test]
    fn torn_utf8_does_not_hide_valid_entries_or_the_next_append() {
        let (_dir, root, undo) = test_workspace();
        let file = root.join("a");
        undo.record("one", &file, None, b"first").unwrap();
        undo.open_journal().unwrap().write_all(b"{\"path\":\"\xe2").unwrap();
        undo.record("two", &file, None, b"second").unwrap();
        assert_eq!(undo.all().unwrap().iter().map(|c| c.id).collect::<Vec<_>>(), [1, 2]);
    }

    #[test]
    fn simultaneous_chats_get_distinct_ids() {
        let (_dir, root, undo) = test_workspace();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| undo.record("chat", &root.join("note"), None, b"note").unwrap());
            }
        });
        assert_eq!(undo.all().unwrap().iter().map(|c| c.id).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
    }
}
