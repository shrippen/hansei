//! Takes writes back and opens decided files again.

use std::collections::HashSet;

use hansei_batch::{Change, File, FileStatus, Status, Version};
use hansei_diff::compare;
use hansei_journal::Entry;
use hansei_vault::hash;

use crate::masks::{DEFAULT_LAYOUT, compared};
use crate::review::file_mut;
use crate::tasks::add_sources;
use crate::{BatchSummary, CompareView, Error, Event, FileSummary, JournalView, Result, Service};

impl Service {
    /// Puts a decided file back into review, undecided; nothing is written yet. It is used
    /// after an undo or to change a skipped file. If you changed the note since, the proposal
    /// moves onto your text; if it no longer fits there, the file stays as it is.
    /// Not during an AI run: it works on the old text and would propose to remove yours.
    pub(crate) fn reopen_file(&self, id: &str, path: &str) -> Result<FileSummary> {
        let mut store = self.store();
        let now = self.timestamp();
        let batch = store.get_mut(id)?;
        if batch.revising || self.is_running(id) {
            return Err(Error::Running);
        }
        let file = file_mut(batch, path)?;
        if file.status == FileStatus::Applied {
            return Err(self.error("notOpen", &[]));
        }
        let current = self.0.vault.read(path)?;
        let exists = current.is_some();
        let current = current.unwrap_or_default();
        let content = self
            .onto(file, &current)
            .map_err(|_| self.error("staleClosed", &[&path]))?;

        if let Some(last) = file.latest().filter(|last| last.content != content) {
            let version = Version {
                content,
                created: now,
                ..last.clone()
            };
            file.add_version(version);
        }
        file.set_base(&current, exists);
        file.status = FileStatus::Open;
        file.decisions.clear();
        file.reasons.clear();
        if exists {
            add_sources(batch, [path]);
        }
        batch.status = Status::Review;
        batch.updated = now;
        self.saved_file(&mut store, id, path)
    }

    /// Takes back the last write of the batch to a note.
    pub(crate) fn undo_last(&self, id: &str, path: &str) -> Result<FileSummary> {
        let mut store = self.store();
        let batch = store.get_mut(id)?;
        self.undo(file_mut(batch, path)?)?;
        batch.status = Status::Review;
        batch.updated = self.timestamp();
        let summary = self.saved_file(&mut store, id, path)?;
        self.toast(self.text("undone", &[&path]));
        Ok(summary)
    }

    /// Restores every note the batch wrote.
    pub(crate) fn undo_all(&self, id: &str) -> Result<BatchSummary> {
        let mut store = self.store();
        let batch = store.get_mut(id)?;
        let mut errors = Vec::new();
        for file in &mut batch.files {
            while self.is_written(file) {
                if let Err(error) = self.undo(file) {
                    errors.push(error.to_string());
                    break;
                }
            }
        }
        batch.status = Status::Review;
        batch.updated = self.timestamp();
        self.save(&mut store, id)?;
        self.publish(&Event::batch(id));
        let batch = store.get(id)?;
        self.toast(self.text("undone", &[&batch.title]));
        if errors.is_empty() {
            return Ok(self.summary(batch));
        }
        Err(Error::Text(errors.join("\n")))
    }

    /// Whether a write of the batch to this note is in place.
    pub(crate) fn is_written(&self, file: &File) -> bool {
        !file.journal.is_empty()
            && self
                .0
                .journal
                .get(&file.journal)
                .is_ok_and(|entry| !entry.undone)
    }

    /// The status of a file whose open proposal writes nothing: an earlier write stays, e.g.
    /// a note accepted before the AI's question about it was answered.
    pub(crate) fn settled(&self, file: &File) -> FileStatus {
        if self.is_written(file) {
            FileStatus::Applied
        } else {
            FileStatus::Skipped
        }
    }

    /// Takes back the last write of the batch to a note. If an earlier one is still in place,
    /// the note is open again on its present text: the proposal then holds what was taken
    /// back and what was still open on top of it, so neither gets lost.
    fn undo(&self, file: &mut File) -> Result<()> {
        if !self.is_written(file) {
            return Err(Error::Text(format!(
                "{} was not written by this batch",
                file.path
            )));
        }
        let entry = self.0.journal.get(&file.journal)?;
        let was_open = file.status == FileStatus::Open;
        // The written text with the open proposal, if there is one, on top.
        let wanted = if was_open {
            self.onto(file, &entry.after)?
        } else {
            entry.after.clone()
        };
        self.undo_write(&entry)?;

        // A proposal on top of the written text now stands on the text before it.
        let is_on_top = was_open || hash(&entry.after) == file.base_hash;
        file.journal.clone_from(&entry.follows);
        file.status = if self.is_written(file) {
            FileStatus::Open
        } else {
            FileStatus::Undone
        };
        let is_open = file.status == FileStatus::Open;
        if is_on_top || is_open {
            file.set_base(&entry.before, entry.existed);
            file.decisions.clear();
            file.reasons.clear();
        }
        if (was_open || is_open) && wanted != file.content() {
            // The reasons of every round: the changes come from several.
            let why: Vec<Change> = file
                .versions
                .iter()
                .flat_map(|version| version.changes.clone())
                .collect();
            file.add_version(Version {
                content: wanted,
                author: file.latest().map(|last| last.author).unwrap_or_default(),
                changes: why,
                created: self.timestamp(),
                ..Version::default()
            });
        }
        Ok(())
    }

    /// The whole proposal placed on another text of the note.
    fn onto(&self, file: &File, text: &str) -> Result<String> {
        if hash(text) == file.base_hash {
            return Ok(file.content().to_owned());
        }
        file.diff()
            .rebase(text, |_| true)
            .map_err(|_| self.error("stale", &[&file.path]))
    }

    /// Puts the text before a write back, if nobody changed the note since. If it is back
    /// already, e.g. because the journal failed after an undo, only the journal is missing.
    fn undo_write(&self, entry: &Entry) -> Result<()> {
        let path = entry.path.as_str();
        let current = self.0.vault.read(path)?;
        let before = entry.existed.then_some(&entry.before);
        if current.as_ref() != before {
            if hash(&current.unwrap_or_default()) != entry.after_hash {
                return Err(self.error("changedSince", &[&path]));
            }
            match before {
                Some(text) => self.0.vault.write(path, text)?,
                None => self.0.vault.remove(path)?,
            }
        }
        self.0.journal.mark_undone(&entry.id, self.timestamp())?;
        self.forget_report();
        Ok(())
    }

    /// The latest writes, newest first.
    pub(crate) fn journal_views(&self, limit: usize) -> Vec<JournalView> {
        // Newest first: the later write comes before the one it covers.
        let mut covered = HashSet::new();
        self.0
            .journal
            .list(limit)
            .into_iter()
            .map(|entry| {
                if !entry.undone {
                    covered.insert(entry.follows.clone());
                }
                let hunks = &compare(&entry.before, &entry.after).hunks;
                JournalView {
                    covered: covered.contains(&entry.id),
                    added: hunks.iter().map(|hunk| hunk.new_lines.len()).sum(),
                    removed: hunks.iter().map(|hunk| hunk.old_lines.len()).sum(),
                    new: !entry.existed,
                    id: entry.id,
                    batch: entry.batch,
                    title: entry.title,
                    path: entry.path,
                    time: entry.time,
                    undone: entry.undone,
                }
            })
            .collect()
    }

    /// What one write changed (secrets masked).
    pub(crate) fn journal_rows(&self, id: &str) -> Result<CompareView> {
        let entry = self.0.journal.get(id)?;
        Ok(CompareView {
            from: 0,
            to: 0,
            rows: compared(&entry.before, &entry.after, DEFAULT_LAYOUT),
        })
    }
}
