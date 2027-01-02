//! Your decisions: accept, reject, edit. A fully decided file is written to the vault.

use hansei_batch::{Author, Batch, Decision, File, FileStatus, Status, Store, Version};
use hansei_journal::Entry;
use hansei_vault::hash;
use jiff::Timestamp;

use crate::flow::{next_file, next_hunk};
use crate::own::{OwnEdit, decide_own};
use crate::review::{file_mut, file_of, no_version};
use crate::tasks::add_sources;
use crate::{DecideResult, Error, Event, EventKind, FileSummary, Result, Service};

/// What became of a file whose last change was decided.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fate {
    Written,
    Skipped,
}

impl Service {
    /// Accepts, rejects or reopens one change. When the last change of a file is decided, the
    /// file is written to the vault (if anything was accepted) and journaled.
    pub(crate) fn decide_hunk(
        &self,
        id: &str,
        path: &str,
        hunk: &str,
        decision: Decision,
        reason: &str,
    ) -> Result<DecideResult> {
        let mut store = self.store();
        let file = self.editable(&mut store, id, path)?;
        let hunks = &file.diff().hunks;
        let at = hunks
            .iter()
            .position(|h| h.id == hunk)
            .ok_or(Error::NoHunk)?;

        let before = file.decision(hunk);
        file.decide(hunk, decision);
        if decision == Decision::Rejected && !reason.is_empty() {
            file.reasons.insert(hunk.to_owned(), reason.to_owned());
        } else {
            file.reasons.remove(hunk);
        }
        if before == Decision::Pending && decision != Decision::Pending {
            self.raise_history(self.0.stats.reviewed(&self.now(), 1));
        }
        self.after_decision(&mut store, id, path, at)
    }

    /// Accepts or rejects all open changes of a file at once.
    pub(crate) fn decide_open(
        &self,
        id: &str,
        path: &str,
        decision: Decision,
    ) -> Result<DecideResult> {
        let mut store = self.store();
        let file = self.editable(&mut store, id, path)?;
        let mut count = 0;
        for hunk in &file.diff().hunks {
            if file.decision(&hunk.id) == Decision::Pending {
                file.decide(&hunk.id, decision);
                count += 1;
            }
        }
        self.raise_history(self.0.stats.reviewed(&self.now(), count));
        self.after_decision(&mut store, id, path, 0)
    }

    /// The file, if its changes can be decided now.
    fn editable<'a>(&self, store: &'a mut Store, id: &str, path: &str) -> Result<&'a mut File> {
        let batch = store.get_mut(id)?;
        let is_running = self.is_running(&batch.id);
        let file = file_mut(batch, path)?;
        if is_running {
            return Err(Error::Running);
        }
        if file.status != FileStatus::Open {
            return Err(self.error("notOpen", &[]));
        }
        Ok(file)
    }

    /// Writes a fully decided file and closes the batch when nothing is open.
    fn after_decision(
        &self,
        store: &mut Store,
        id: &str,
        path: &str,
        at: usize,
    ) -> Result<DecideResult> {
        let batch = store.get_mut(id)?;
        batch.updated = self.timestamp();
        let file = file_of(batch, path)?;
        let next = next_hunk(file, at);
        let fate = if file.open() > 0 {
            None
        } else {
            match self.write_accepted(batch, path) {
                Ok(fate) => Some(fate),
                Err(error) => return Err(self.saved_error(store, id, error)),
            }
        };

        let done = is_finished(batch);
        if done {
            batch.status = Status::Done;
        }
        self.save(store, id)?;
        let batch = store.get(id)?;
        let message = match fate {
            Some(Fate::Written) => self.text("written", &[&path]),
            Some(Fate::Skipped) => self.text("skipped", &[&path]),
            None => String::new(),
        };
        self.announce(batch, path, fate, &message);
        Ok(DecideResult {
            file: self.file_summary(file_of(batch, path)?),
            batch: self.summary(batch),
            next,
            next_file: fate.map(|_| next_file(batch, path)).unwrap_or_default(),
            written: fate == Some(Fate::Written),
            skipped: fate == Some(Fate::Skipped),
            done,
            message,
        })
    }

    /// An error of a write, together with the one of saving the batch after it.
    fn saved_error(&self, store: &mut Store, id: &str, error: Error) -> Error {
        match self.save(store, id) {
            Ok(()) => error,
            Err(unsaved) => Error::Text(format!("{error} · {unsaved}")),
        }
    }

    /// One toast per decision; a written file offers undo.
    fn announce(&self, batch: &Batch, path: &str, fate: Option<Fate>, message: &str) {
        self.publish(&Event::batch(&batch.id));
        let mut parts = Vec::new();
        if !message.is_empty() {
            parts.push(message.to_owned());
        }
        if batch.status == Status::Done {
            parts.push(self.text("batchDone", &[&batch.title]));
        }
        if parts.is_empty() {
            return;
        }
        let mut toast = Event::new(EventKind::Toast)
            .of(&batch.id)
            .text(parts.join(" · "));
        if fate == Some(Fate::Written) {
            path.clone_into(&mut toast.path);
        }
        self.publish(&toast);
    }

    /// Writes the accepted changes of a decided file. Nothing accepted: the file is skipped.
    fn write_accepted(&self, batch: &mut Batch, path: &str) -> Result<Fate> {
        let file = file_of(batch, path)?;
        let diff = file.diff();
        let is_accepted = |id: &str| file.decision(id) == Decision::Accepted;
        if !diff.hunks.iter().any(|hunk| is_accepted(&hunk.id)) {
            let status = self.settled(file);
            file_mut(batch, path)?.status = status;
            return Ok(Fate::Skipped);
        }

        let current = self.0.vault.read(path)?;
        let existed = current.is_some();
        let current = current.unwrap_or_default();
        let after = if existed == file.exists && hash(&current) == file.base_hash {
            diff.apply(|hunk| is_accepted(&hunk.id))
        } else {
            // The note changed behind the proposal: place the changes in the new content if
            // they still fit.
            diff.rebase(&current, |hunk| is_accepted(&hunk.id))
                .map_err(|_| self.error("stale", &[&path]))?
        };
        let follows = if self.is_written(file) {
            file.journal.clone()
        } else {
            String::new()
        };

        if existed {
            add_sources(batch, [path]);
        }
        let now = self.timestamp();
        // The journal comes first: a note never changes without an entry to take it back with.
        let entry = self.0.journal.add(Entry {
            batch: batch.id.clone(),
            title: batch.title.clone(),
            path: path.to_owned(),
            existed,
            before: current,
            after_hash: hash(&after),
            after: after.clone(),
            time: now,
            follows,
            ..Entry::default()
        })?;
        if let Err(error) = self.0.vault.write(path, &after) {
            return Err(self.unwritten(&entry, now, error.into()));
        }

        let file = file_mut(batch, path)?;
        file.status = FileStatus::Applied;
        file.applied = Some(now);
        file.journal = entry;
        self.forget_report();
        Ok(Fate::Written)
    }

    /// Takes back the entry of a write that failed. If that fails as well, the error names both.
    fn unwritten(&self, entry: &str, now: Timestamp, error: Error) -> Error {
        match self.0.journal.mark_undone(entry, now) {
            Ok(()) => error,
            Err(unmarked) => Error::Text(format!("{error} · {unmarked}")),
        }
    }

    /// Replaces the new side of one change with your own text; this creates a version.
    pub(crate) fn replace_hunk(
        &self,
        id: &str,
        path: &str,
        hunk: &str,
        text: &str,
    ) -> Result<FileSummary> {
        let mut store = self.store();
        let file = self.editable(&mut store, id, path)?;
        let diff = file.diff();
        let target = diff
            .hunks
            .iter()
            .find(|h| h.id == hunk)
            .ok_or(Error::NoHunk)?;

        // Rebuild the proposal: every other change as proposed, this one with your text.
        let yours: Vec<String> = if text.is_empty() {
            Vec::new()
        } else {
            let text = text.strip_suffix('\n').unwrap_or(text);
            text.split('\n').map(str::to_owned).collect()
        };
        let content = diff.apply_with(|h| {
            if h.id == hunk {
                yours.clone()
            } else {
                h.new_lines.clone()
            }
        });
        let edit = OwnEdit {
            hunk: target.clone(),
            lines: yours.len(),
        };
        self.add_own(&mut store, id, path, content, Some(&edit))
    }

    /// Replaces the whole proposal with your own content (the terminal's `$EDITOR`).
    pub(crate) fn replace_proposal(
        &self,
        id: &str,
        path: &str,
        content: &str,
    ) -> Result<FileSummary> {
        let mut store = self.store();
        self.editable(&mut store, id, path)?;
        self.add_own(&mut store, id, path, content.to_owned(), None)
    }

    /// Makes your content the current version; `edit` is the change it replaces, None for the
    /// whole note.
    fn add_own(
        &self,
        store: &mut Store,
        id: &str,
        path: &str,
        content: String,
        edit: Option<&OwnEdit>,
    ) -> Result<FileSummary> {
        let now = self.timestamp();
        let batch = store.get_mut(id)?;
        let file = file_mut(batch, path)?;
        if content == file.content() {
            return Ok(self.file_summary(file));
        }
        let before = file.diff();
        file.add_version(Version {
            content,
            author: Author::User,
            created: now,
            ..Version::default()
        });
        decide_own(file, &before, edit);
        batch.updated = now;
        self.saved_file(store, id, path)
    }

    /// Makes an earlier version current again ("Zurück zu v2").
    pub(crate) fn choose_version(&self, id: &str, path: &str, n: usize) -> Result<FileSummary> {
        let mut store = self.store();
        let file = self.editable(&mut store, id, path)?;
        if n < 1 || n > file.versions.len() {
            return Err(no_version(n));
        }
        if n <= file.outdated {
            return Err(self.error("outdated", &[&n]));
        }
        file.current = n - 1;
        store.get_mut(id)?.updated = self.timestamp();
        self.saved_file(&mut store, id, path)
    }

    /// Saves a batch after a change to one file and returns that file.
    pub(crate) fn saved_file(
        &self,
        store: &mut Store,
        id: &str,
        path: &str,
    ) -> Result<FileSummary> {
        self.save(store, id)?;
        self.publish(&Event::batch(id));
        Ok(self.file_summary(file_of(store.get(id)?, path)?))
    }

    /// Throws a batch away (nothing already written is touched).
    pub(crate) fn discard_batch(&self, id: &str) -> Result<()> {
        self.stop(id, None);
        let mut store = self.store();
        let batch = store.get_mut(id)?;
        batch.status = Status::Discarded;
        batch.updated = self.timestamp();
        self.save(&mut store, id)?;
        self.publish(&Event::batch(id));
        Ok(())
    }
}

/// Whether nothing of a batch is left to review.
pub(crate) fn is_finished(batch: &Batch) -> bool {
    batch.status == Status::Review
        && !batch.revising
        && !batch.files.is_empty()
        && batch
            .files
            .iter()
            .all(|file| file.status != FileStatus::Open)
}
