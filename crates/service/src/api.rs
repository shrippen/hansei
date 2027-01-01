use std::sync::mpsc::Receiver;

use hansei_batch::{Decision, Message};
use hansei_diff::Mode;

use crate::Error;
use crate::views::{
    BatchSummary, BatchView, CompareView, DecideResult, Estimate, Event, FeedbackInput,
    FileSummary, FileView, FindingsView, HomeView, JournalView, ProviderCheck, RuleSectionView,
    SettingsPatch, SettingsView, StatusView, TaskInput,
};

/// Whether secrets show in a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Secrets {
    Masked,
    Revealed,
}

/// Whether the findings may come from memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    Cached,
    Fresh,
}

/// Your answer to a suggested rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accept,
    Dismiss,
}

/// Which rows of a comparison a front end draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub mode: Mode,
    /// Unchanged lines around each change; 0: the usual number, -1: the whole note.
    pub context: i64,
}

/// Ends a subscription, at the latest when it is dropped.
pub struct Unsubscribe(Option<Box<dyn FnOnce() + Send>>);

impl Unsubscribe {
    pub fn new(stop: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Box::new(stop)))
    }
}

impl Drop for Unsubscribe {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

/// What every front end uses. The service implements it in-process, the client of the
/// daemon's socket over JSON-RPC; both stay equal to the method list there.
pub trait Api: Send + Sync {
    fn status(&self) -> Result<StatusView, Error>;
    fn home(&self) -> Result<HomeView, Error>;
    fn findings(&self, freshness: Freshness) -> Result<FindingsView, Error>;
    fn batches(&self) -> Result<Vec<BatchSummary>, Error>;
    fn batch(&self, id: &str) -> Result<BatchView, Error>;
    fn file(
        &self,
        id: &str,
        path: &str,
        layout: Layout,
        secrets: Secrets,
    ) -> Result<FileView, Error>;
    /// How a file changed between two versions (0: the vault note).
    fn compare(
        &self,
        id: &str,
        path: &str,
        from: usize,
        to: usize,
        layout: Layout,
    ) -> Result<CompareView, Error>;
    fn decide(
        &self,
        id: &str,
        path: &str,
        hunk: &str,
        decision: Decision,
        reason: &str,
    ) -> Result<DecideResult, Error>;
    fn decide_file(&self, id: &str, path: &str, decision: Decision) -> Result<DecideResult, Error>;
    fn edit_hunk(&self, id: &str, path: &str, hunk: &str, text: &str)
    -> Result<FileSummary, Error>;
    fn edit_file(&self, id: &str, path: &str, content: &str) -> Result<FileSummary, Error>;
    fn set_version(&self, id: &str, path: &str, n: usize) -> Result<FileSummary, Error>;
    fn reopen(&self, id: &str, path: &str) -> Result<FileSummary, Error>;
    fn undo_file(&self, id: &str, path: &str) -> Result<FileSummary, Error>;
    fn undo_batch(&self, id: &str) -> Result<BatchSummary, Error>;
    /// The latest writes; limit 0: all.
    fn journal(&self, limit: usize) -> Result<Vec<JournalView>, Error>;
    fn journal_diff(&self, id: &str) -> Result<CompareView, Error>;
    fn discard(&self, id: &str) -> Result<(), Error>;
    fn cancel(&self, id: &str) -> Result<(), Error>;
    fn task(&self, input: TaskInput) -> Result<BatchSummary, Error>;
    fn estimate(&self, input: &TaskInput) -> Result<Estimate, Error>;
    fn feedback(&self, input: FeedbackInput) -> Result<Message, Error>;
    /// Asks for a new proposal for one change, or for the whole file if `hunk` is empty.
    fn regenerate(&self, id: &str, path: &str, hunk: &str) -> Result<Message, Error>;
    /// The batch that an accepted rule started, None for a dismissed one.
    fn suggestion(
        &self,
        id: &str,
        suggestion: &str,
        verdict: Verdict,
    ) -> Result<Option<BatchSummary>, Error>;
    fn finding_batch(&self, rule: &str, provider: &str) -> Result<BatchSummary, Error>;
    /// Reads new folders of the old review tool; returns how many.
    fn import(&self) -> Result<usize, Error>;
    fn settings(&self) -> Result<SettingsView, Error>;
    fn set_settings(&self, patch: SettingsPatch) -> Result<SettingsView, Error>;
    fn set_key(&self, provider: &str, key: &str) -> Result<(), Error>;
    fn check_provider(&self, name: &str) -> ProviderCheck;
    fn rule_section(&self, reference: &str) -> Result<RuleSectionView, Error>;
    fn dismiss_update(&self, version: &str) -> Result<(), Error>;
    /// The events from now on, until the second value is dropped.
    fn subscribe(&self) -> (Receiver<Event>, Unsubscribe);
}
