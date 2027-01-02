//! The shapes the front ends receive as JSON. They carry display data only, with secrets
//! masked unless a view is explicitly revealed.

use std::collections::BTreeMap;

use hansei_batch::{
    Column, Counts, Decision, FileStatus, Found, Message, Scope, Source, Status, Suggestion, Usage,
};
use hansei_config::{ProviderKind, Rulebook, Style};
use hansei_diff::{Mode, Row};
use hansei_rules::Report;
use hansei_stats::MonthCost;
use hansei_update::Release;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One AI provider.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProviderView {
    pub name: String,
    pub kind: ProviderKind,
    pub model: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub base_url: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub fallback: String,
    pub local: bool,
    pub has_key: bool,
    #[serde(rename = "default")]
    pub is_default: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub price_in: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub price_out: f64,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

/// The header information of every screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusView {
    pub version: String,
    pub vault: String,
    /// For obsidian://open links.
    pub vault_name: String,
    pub allowed: Vec<String>,
    pub blocked: Vec<String>,
    /// Allowed folders and their sub folders (two levels), for scope pickers.
    pub scopes: Vec<String>,
    pub notes: usize,
    pub scanned: Timestamp,
    pub provider: String,
    pub providers: Vec<ProviderView>,
    pub style: Style,
    pub lang: String,
    pub demo: bool,
    pub running: usize,
    /// Quick reasons for rejecting and feedback.
    pub reasons: Vec<ReasonView>,
}

/// One quick reason and where it is offered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReasonView {
    pub code: String,
    pub label: String,
    pub reject: bool,
    pub feedback: bool,
}

/// The state of a file as it is shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileState {
    #[default]
    Open,
    Applied,
    Skipped,
    Undone,
    /// Open, but the note changed since the proposal was made.
    Stale,
}

impl From<FileStatus> for FileState {
    fn from(status: FileStatus) -> Self {
        match status {
            FileStatus::Open => Self::Open,
            FileStatus::Applied => Self::Applied,
            FileStatus::Skipped => Self::Skipped,
            FileStatus::Undone => Self::Undone,
        }
    }
}

/// One file in a batch list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSummary {
    pub path: String,
    pub status: FileState,
    pub open: usize,
    pub hunks: usize,
    pub accepted: usize,
    pub versions: usize,
    /// The last version came from a revision.
    pub feedback: bool,
    pub new: bool,
}

/// The notes a find-only task reported: how many in lists, which ones in a single batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Reported {
    Count(usize),
    Notes(Vec<Found>),
}

impl Reported {
    pub fn count(&self) -> usize {
        match self {
            Self::Count(count) => *count,
            Self::Notes(notes) => notes.len(),
        }
    }

    pub fn notes(&self) -> &[Found] {
        match self {
            Self::Count(_) => &[],
            Self::Notes(notes) => notes,
        }
    }
}

/// One batch in lists and on the board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchSummary {
    pub id: String,
    pub title: String,
    pub topic: String,
    pub status: Status,
    pub column: Column,
    pub source: Source,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub progress: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    pub counts: Counts,
    pub questions: usize,
    pub found: Reported,
    pub revising: bool,
    pub running: bool,
    pub created: Timestamp,
    pub updated: Timestamp,
    pub usage: Usage,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule: String,
    pub files: Vec<FileSummary>,
}

/// A batch with its thread.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchView {
    #[serde(flatten)]
    pub batch: BatchSummary,
    pub instruction: String,
    pub summary: String,
    pub scope: Vec<String>,
    pub thread: Vec<Message>,
    pub suggestions: Vec<Suggestion>,
    /// File to show when the batch opens.
    pub first: String,
}

/// One change with its state and explanation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HunkView {
    pub id: String,
    pub index: usize,
    pub heading: String,
    pub state: Decision,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rule: String,
    /// Your reason for rejecting.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rejected: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    /// Thread messages about this change.
    pub feedback: usize,
    /// Decided: only its header shows unless it is current or opened by hand.
    pub folded: bool,
}

/// One version of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionView {
    pub n: usize,
    pub author: hansei_batch::Author,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    pub created: Timestamp,
}

/// Everything the review screen needs for one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileView {
    pub batch: String,
    pub path: String,
    pub status: FileStatus,
    pub stale: bool,
    pub exists: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub summary: String,
    pub mode: Mode,
    pub rows: Vec<Row>,
    /// Per row: hidden when all these changes are folded.
    pub folds: Vec<Vec<usize>>,
    pub hunks: Vec<HunkView>,
    /// Change to show when the file opens.
    pub first: usize,
    pub versions: Vec<VersionView>,
    /// Number of the version shown.
    pub current: usize,
    /// Number of the first version you can go back to; those before it were made for an older
    /// text of the note.
    pub oldest: usize,
    /// The proposed content, masked unless revealed.
    pub content: String,
    /// The vault content the proposal is based on, masked unless revealed.
    pub base: String,
    pub revealed: bool,
}

/// The change between two versions of a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompareView {
    pub from: usize,
    pub to: usize,
    pub rows: Vec<Row>,
}

/// What a decision caused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecideResult {
    pub file: FileSummary,
    pub batch: BatchSummary,
    /// Next open change of the file.
    pub next: usize,
    /// Next open file once this one is finished, empty if none.
    pub next_file: String,
    pub written: bool,
    pub skipped: bool,
    /// The batch is finished.
    pub done: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

/// The rule report with display titles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FindingsView {
    #[serde(flatten)]
    pub report: Report,
    pub titles: BTreeMap<String, String>,
    /// Rule → ID of an open batch built from it.
    pub open: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub andon: Option<AndonView>,
}

/// How fresh and complete Andon's findings are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndonView {
    /// false: a finding that is gone may still hold.
    pub complete: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// None before the first answer.
    pub checked: Option<Timestamp>,
}

/// The start page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeView {
    pub stats: hansei_stats::Summary,
    pub waiting: usize,
    pub waiting_hunks: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<BatchSummary>,
    pub findings: Vec<hansei_rules::Summary>,
    pub titles: BTreeMap<String, String>,
    pub notes: usize,
    /// Rule → ID of an open batch built from it.
    pub open: BTreeMap<String, String>,
    pub checked: Timestamp,
    /// AI costs of this month, one entry per currency.
    pub costs: Vec<MonthCost>,
    /// 0: no limit.
    pub month_limit: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub andon: Option<AndonView>,
    /// A newer release to point at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<Release>,
}

/// The expected size of a task.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Estimate {
    pub notes: usize,
    pub tokens: usize,
    pub cost: f64,
    pub has_price: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub currency: String,
    pub local: bool,
    /// Notes for local models only, which this provider may not see.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<String>,
}

/// One write without its contents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalView {
    pub id: String,
    pub batch: String,
    pub title: String,
    pub path: String,
    pub time: Timestamp,
    pub undone: bool,
    /// A later write of the batch is on top: that one is undone first.
    pub covered: bool,
    pub new: bool,
    pub added: usize,
    pub removed: usize,
}

/// One folder in the settings tree (up to three levels).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderView {
    pub name: String,
    pub path: String,
    pub depth: usize,
    pub allowed: bool,
    pub blocked: bool,
    pub local_only: bool,
    pub rulebook: Vec<String>,
}

/// The editable part of the settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsView {
    pub vault: String,
    pub folders: Vec<FolderView>,
    pub allow: Vec<String>,
    pub block: Vec<String>,
    pub local_only: Vec<String>,
    pub provider: String,
    pub providers: Vec<ProviderView>,
    pub style: Style,
    pub max_batch_files: usize,
    pub review_days: i64,
    pub month_limit: f64,
    pub update_check: bool,
    /// false: a store build, the demo or `HANSEI_UPDATE_CHECK=0`.
    pub update_offered: bool,
    pub review_field: String,
    pub codenames: BTreeMap<String, String>,
    pub required: BTreeMap<String, Vec<String>>,
    pub rulebooks: Vec<Rulebook>,
    pub default_rules: Vec<String>,
    pub path: String,
}

/// Changes settings; what is missing stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SettingsPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_only: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<ProviderView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codenames: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required: Option<BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_days: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub month_limit: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_check: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rulebooks: Option<Vec<Rulebook>>,
}

/// The result of testing a provider.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCheck {
    pub ok: bool,
    pub message: String,
    pub models: Vec<String>,
}

/// One section of a rulebook note, e.g. "Design.md › Secrets".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSectionView {
    pub file: String,
    pub heading: String,
    pub text: String,
}

/// Starts an AI task.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TaskInput {
    pub instruction: String,
    #[serde(deserialize_with = "null_default")]
    pub scope: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider: String,
    /// Only list affected notes, propose nothing.
    #[serde(skip_serializing_if = "is_false")]
    pub find_only: bool,
}

/// Sends feedback to the AI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FeedbackInput {
    pub batch: String,
    #[serde(deserialize_with = "scope")]
    pub scope: Scope,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hunk: String,
    pub text: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quick: String,
    #[serde(skip_serializing_if = "is_false")]
    pub remember: bool,
}

/// What a front end is told when something changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Batch,
    Progress,
    Ai,
    Toast,
    /// Something was not saved; front ends show it until it is dismissed.
    Error,
    Vault,
    Settings,
    /// Live token use of a running batch, a JSON [`Usage`] in the text.
    Usage,
}

/// Pushed to subscribers when something changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub kind: EventKind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub batch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// A toast about a written file: offers undo.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
}

impl Event {
    pub(crate) fn new(kind: EventKind) -> Self {
        Self {
            kind,
            batch: String::new(),
            text: String::new(),
            path: String::new(),
        }
    }

    pub(crate) fn batch(id: &str) -> Self {
        Self::new(EventKind::Batch).of(id)
    }

    pub(crate) fn of(mut self, batch: &str) -> Self {
        batch.clone_into(&mut self.batch);
        self
    }

    pub(crate) fn text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }
}

/// Reads null as the default: the KDE app and scripts may send it for an empty list.
fn null_default<'de, D, T>(source: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(source)?.unwrap_or_default())
}

/// Reads a missing or empty scope as the whole batch.
fn scope<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Scope, D::Error> {
    match null_default::<D, String>(source)?.as_str() {
        "" | "batch" => Ok(Scope::Batch),
        "file" => Ok(Scope::File),
        "hunk" => Ok(Scope::Hunk),
        other => Err(serde::de::Error::custom(format!("unknown scope {other:?}"))),
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde asks for this form"
)]
fn is_zero(n: &f64) -> bool {
    *n == 0.0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde asks for this form"
)]
fn is_false(b: &bool) -> bool {
    !*b
}
