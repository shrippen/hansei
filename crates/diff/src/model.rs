//! The types a front end sees; their JSON form is stored and sent to clients.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Row layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// Side by side, one row per aligned line pair.
    Split,
    /// Git style.
    Unified,
}

/// How a UI draws a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowKind {
    /// Unchanged line, both sides.
    #[serde(rename = "ctx")]
    Context,
    /// Changed line pair, both sides with word spans.
    #[serde(rename = "change")]
    Change,
    /// Line only on the left; the right side is a filler.
    #[serde(rename = "del")]
    Delete,
    /// Line only on the right; the left side is a filler.
    #[serde(rename = "add")]
    Insert,
    /// Hidden unchanged lines.
    #[serde(rename = "gap")]
    Gap,
    /// Header before each hunk.
    #[serde(rename = "hunk")]
    Hunk,
}

/// A piece of a line; `changed` marks the words that differ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Seg {
    #[serde(rename = "t", default)]
    pub text: String,
    #[serde(rename = "c", default, skip_serializing_if = "is_unchanged")]
    pub changed: bool,
}

/// One line of the diff view. In split mode both sides share the row,
/// so both panes scroll together even across deletions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub kind: RowKind,
    /// Index of the hunk, -1 outside of one.
    pub hunk: i64,
    #[serde(skip_serializing_if = "is_zero")]
    pub old_no: usize,
    #[serde(skip_serializing_if = "is_zero")]
    pub new_no: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub old: Vec<Seg>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub new: Vec<Seg>,
    #[serde(skip_serializing_if = "is_zero")]
    pub gap: usize,
}

// An empty context row, the base the layout fills in.
impl Default for Row {
    fn default() -> Self {
        Row {
            kind: RowKind::Context,
            hunk: 0,
            old_no: 0,
            new_no: 0,
            old: Vec::new(),
            new: Vec::new(),
            gap: 0,
        }
    }
}

/// One contiguous change.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hunk {
    pub id: String,
    pub index: usize,
    /// 0-based line index in the old text.
    pub old_start: usize,
    #[serde(
        default,
        serialize_with = "empty_as_null",
        deserialize_with = "null_as_empty"
    )]
    pub old_lines: Vec<String>,
    pub new_start: usize,
    #[serde(
        default,
        serialize_with = "empty_as_null",
        deserialize_with = "null_as_empty"
    )]
    pub new_lines: Vec<String>,
    /// Line before the hunk in the old text, for rebasing.
    #[serde(skip)]
    pub before: String,
    /// Line after the hunk in the old text.
    #[serde(skip)]
    pub after: String,
    #[serde(skip)]
    pub has_prev: bool,
    #[serde(skip)]
    pub has_next: bool,
    pub heading: String,
}

fn is_unchanged(changed: &bool) -> bool {
    !*changed
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

// A side without lines is `null` in stored batches, not `[]`.
fn empty_as_null<S: Serializer>(lines: &[String], s: S) -> Result<S::Ok, S::Error> {
    (!lines.is_empty()).then_some(lines).serialize(s)
}

fn null_as_empty<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    Option::<Vec<String>>::deserialize(d).map(Option::unwrap_or_default)
}
