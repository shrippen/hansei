//! The types of a batch as they are stored and sent to the front ends.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use hansei_diff::Diff;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The life cycle of a batch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// The AI builds the first proposal.
    #[default]
    Working,
    /// Waiting for your review.
    Review,
    /// Every file is decided.
    Done,
    /// The AI run failed, see `error`.
    Failed,
    /// Thrown away.
    Discarded,
}

/// Where a batch sits on the board (Werkbank).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Column {
    Working,
    Review,
    /// An AI question is open or a revision runs.
    Feedback,
    Done,
    Failed,
}

/// Where a batch came from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Ai,
    /// Built from rule findings without AI.
    Rules,
    /// The old review-queue/ folder.
    Import,
    /// A rulebook change suggested from repeated feedback.
    Rule,
}

/// Your decision on one change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    Accepted,
    Rejected,
    #[default]
    Pending,
}

impl Decision {
    /// The name as in files and answers, for the AI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Pending => "pending",
        }
    }
}

/// The state of one file in a batch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    #[default]
    Open,
    /// Written to the vault.
    Applied,
    /// Every change rejected, nothing written.
    Skipped,
    /// The write was undone.
    Undone,
}

impl FileStatus {
    /// The name as in files and answers, for the AI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Applied => "applied",
            Self::Skipped => "skipped",
            Self::Undone => "undone",
        }
    }
}

/// Who wrote a version or message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    #[default]
    Ai,
    User,
    Rules,
    Import,
    System,
}

impl Author {
    /// The name as in files and answers, for the AI.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ai => "ai",
            Self::User => "user",
            Self::Rules => "rules",
            Self::Import => "import",
            Self::System => "system",
        }
    }
}

/// What a feedback message is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    #[default]
    Batch,
    File,
    Hunk,
}

/// The AI's explanation of one edit, matched to hunks by text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub before: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub after: String,
    pub reason: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule: String,
}

/// One proposed content of a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Version {
    /// From 1.
    pub n: usize,
    pub content: String,
    pub author: Author,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Change>,
    pub created: Timestamp,
}

/// One note in a batch.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct File {
    pub path: String,
    pub base: String,
    pub base_hash: String,
    pub exists: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    pub versions: Vec<Version>,
    /// Index into `versions`.
    pub current: usize,
    /// How many versions were made for an older text of the note: compared with the present
    /// one, they would take your own changes back.
    #[serde(skip_serializing_if = "is_none_yet")]
    pub outdated: usize,
    pub decisions: BTreeMap<String, Decision>,
    /// Hunk ID → your reason for rejecting.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub reasons: BTreeMap<String, String>,
    pub status: FileStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub applied: Option<Timestamp>,
    /// Journal entry of the last write.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub journal: String,

    /// The last comparison and the texts it belongs to.
    #[serde(skip)]
    pub(crate) diff: RefCell<Option<(String, Arc<Diff>)>>,
}

/// One entry of the feedback thread.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub id: String,
    pub role: Author,
    pub text: String,
    pub scope: Scope,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hunk: String,
    /// The quick reason you chose, e.g. "wrong-fact".
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quick: String,
    /// "Als Regel merken"
    #[serde(skip_serializing_if = "is_false")]
    pub remember: bool,
    /// The AI asks you.
    #[serde(skip_serializing_if = "is_false")]
    pub question: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub answered: bool,
    /// File → version this round created.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub versions: BTreeMap<String, usize>,
    pub created: Timestamp,
}

/// A note a find-only task reports, with the reason.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Found {
    pub path: String,
    pub reason: String,
}

/// The tokens of all AI runs of a batch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    #[serde(rename = "in")]
    pub input: u64,
    #[serde(rename = "out")]
    pub output: u64,
    #[serde(skip_serializing_if = "is_zero")]
    pub cost: f64,
}

/// What became of a suggestion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionStatus {
    #[default]
    Open,
    Accepted,
    Dismissed,
}

/// A rulebook change proposed from repeated feedback.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Suggestion {
    pub id: String,
    pub text: String,
    pub count: usize,
    pub status: SuggestionStatus,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub batch: String,
    /// The rulebook note the rule would go to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub target: String,
}

/// A group of proposals on one topic.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Batch {
    pub id: String,
    pub title: String,
    pub topic: String,
    pub instruction: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<String>,
    /// Notes whose text the batch holds or the AI got; None: unknown.
    pub sources: Option<Vec<String>>,
    pub source: Source,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub provider: String,
    pub status: Status,
    #[serde(skip_serializing_if = "is_false")]
    pub revising: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub progress: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub summary: String,
    pub created: Timestamp,
    pub updated: Timestamp,
    pub files: Vec<File>,
    pub thread: Vec<Message>,
    pub usage: Usage,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<Suggestion>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub import_dir: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub found: Vec<Found>,
    /// Rule ID of a batch built from findings.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rule: String,
    /// IDs of Andon's findings it works on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub claims: Vec<String>,

    /// Why the last save failed; None once a save worked.
    #[serde(skip)]
    pub save_error: Option<String>,
}

/// The review progress.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub files: usize,
    /// Files applied or skipped.
    pub done: usize,
    pub hunks: usize,
    pub accepted: usize,
    pub rejected: usize,
}

fn is_false(value: &bool) -> bool {
    !value
}

fn is_none_yet(count: &usize) -> bool {
    *count == 0
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}
