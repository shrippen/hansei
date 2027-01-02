//! Proposals grouped by topic: files, versions, decisions per change and the feedback thread
//! with the AI.
//!
//! ```text
//! Batch ── File ── Version v1, v2, v3 …   (content proposed by AI, rules, import or you)
//!    │        └─ Decisions (hunk ID → accepted/rejected, survive revisions)
//!    └─ Thread (feedback and AI replies, scoped to batch, file or hunk)
//! ```

mod legacy;
mod model;
mod store;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use hansei_diff::{Diff, Hunk};
use jiff::{Timestamp, Zoned};
pub use legacy::legacy_batches;
pub use model::{
    Author, Batch, Change, Column, Counts, Decision, File, FileStatus, Found, Message, Scope,
    Source, Status, Suggestion, SuggestionStatus, Usage, Version,
};
pub use store::{Claims, Error, Store};

const ID_BYTES: usize = 2;

/// A sortable unique ID, e.g. "20260927-141205-3fa9".
pub fn new_id() -> String {
    let mut random = [0; ID_BYTES];
    // Without random numbers the system cannot run Hansei's network code either.
    getrandom::fill(&mut random).expect("the system's random numbers");
    format!(
        "{}-{:04x}",
        Zoned::now().strftime("%Y%m%d-%H%M%S"),
        u16::from_be_bytes(random)
    )
}

impl Batch {
    pub fn file(&self, path: &str) -> Option<&File> {
        self.files.iter().find(|file| file.path == path)
    }

    pub fn file_mut(&mut self, path: &str) -> Option<&mut File> {
        self.files.iter_mut().find(|file| file.path == path)
    }

    /// The column of the board.
    pub fn column(&self) -> Column {
        match self.status {
            Status::Failed => Column::Failed,
            Status::Done => Column::Done,
            Status::Working if !self.revising => Column::Working,
            _ if self.revising || self.open_questions() > 0 => Column::Feedback,
            _ => Column::Review,
        }
    }

    /// The AI's questions you have not answered yet.
    pub fn open_questions(&self) -> usize {
        self.thread
            .iter()
            .filter(|message| message.question && !message.answered)
            .count()
    }

    /// Appends to the thread and returns the message. A message without ID or time gets them.
    pub fn add_message(&mut self, mut message: Message) -> Message {
        if message.id.is_empty() {
            message.id = new_id();
        }
        if message.created == Timestamp::default() {
            message.created = Timestamp::now();
        }
        // A reply from you answers all open questions of the batch.
        if message.role == Author::User {
            self.thread
                .iter_mut()
                .filter(|m| m.question)
                .for_each(|m| m.answered = true);
        }
        self.updated = message.created;
        self.thread.push(message.clone());
        message
    }

    /// The progress of the whole batch.
    pub fn counts(&self) -> Counts {
        let mut counts = Counts {
            files: self.files.len(),
            ..Counts::default()
        };
        for file in &self.files {
            counts.done += usize::from(file.status != FileStatus::Open);
            for hunk in &file.diff().hunks {
                counts.hunks += 1;
                match file.decision(&hunk.id) {
                    Decision::Accepted => counts.accepted += 1,
                    Decision::Rejected => counts.rejected += 1,
                    Decision::Pending => {}
                }
            }
        }
        counts
    }
}

impl File {
    /// An open file without a version yet, based on the note as it is.
    pub fn new(path: &str, base: &str, exists: bool) -> Self {
        let mut file = Self {
            path: path.to_owned(),
            ..Self::default()
        };
        file.set_base(base, exists);
        file
    }

    /// Puts the file on another text of the note.
    pub fn set_base(&mut self, base: &str, exists: bool) {
        self.base = base.to_owned();
        self.base_hash = hansei_vault::hash(base);
        self.exists = exists;
    }

    /// Puts the file on a newer text of the note, for the version that comes next.
    pub fn move_base(&mut self, base: &str, exists: bool) {
        self.set_base(base, exists);
        self.outdated = self.versions.len();
    }

    /// The current version, None before the first one.
    pub fn latest(&self) -> Option<&Version> {
        self.versions.get(self.current)
    }

    /// The text of the current version; without one, the note as it is.
    pub fn content(&self) -> &str {
        self.latest().map_or(&self.base, |version| &version.content)
    }

    /// Appends a version and makes it current; it gets its number, and the time if it has none.
    pub fn add_version(&mut self, mut version: Version) -> &Version {
        version.n = self.versions.len() + 1;
        if version.created == Timestamp::default() {
            version.created = Timestamp::now();
        }
        self.current = self.versions.len();
        self.versions.push(version);
        &self.versions[self.current]
    }

    /// Compares the base with the current version; kept until either changes.
    pub fn diff(&self) -> Arc<Diff> {
        let (number, content) = (self.latest().map_or(0, |version| version.n), self.content());
        let key = format!(
            "{}/{}/{number}/{}",
            self.base_hash,
            self.base.len(),
            content.len()
        );
        let mut kept = self.diff.borrow_mut();
        if let Some((_, diff)) = kept.as_ref().filter(|(of, _)| *of == key) {
            return Arc::clone(diff);
        }
        let diff = Arc::new(hansei_diff::compare(&self.base, content));
        *kept = Some((key, Arc::clone(&diff)));
        diff
    }

    pub fn decision(&self, hunk: &str) -> Decision {
        self.decisions.get(hunk).copied().unwrap_or_default()
    }

    /// Stores a decision; `Pending` takes it back.
    pub fn decide(&mut self, hunk: &str, decision: Decision) {
        if decision == Decision::Pending {
            self.decisions.remove(hunk);
            return;
        }
        self.decisions.insert(hunk.to_owned(), decision);
    }

    /// The undecided changes of the current version.
    pub fn open(&self) -> usize {
        self.diff()
            .hunks
            .iter()
            .filter(|hunk| self.decision(&hunk.id) == Decision::Pending)
            .count()
    }

    /// The AI's explanation of a change, found by the text it changed.
    pub fn explanation(&self, hunk: &Hunk) -> Option<&Change> {
        let changes = &self.latest()?.changes;
        let (old, new) = (hunk.old_lines.join("\n"), hunk.new_lines.join("\n"));

        let by_result = |change: &&Change| match change.after.as_str() {
            "" => holds(&old, &change.before),
            after => holds(&new, after),
        };
        changes
            .iter()
            .find(by_result)
            .or_else(|| changes.iter().find(|change| holds(&old, &change.before)))
    }
}

/// Compares after trimming, so the AI's snippet may differ in white space around it.
fn holds(text: &str, snippet: &str) -> bool {
    let snippet = snippet.trim();
    !snippet.is_empty() && text.contains(snippet)
}
