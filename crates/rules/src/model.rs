//! What a check reports. The JSON names are what the front ends read.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Names a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Id {
    /// Plain-text password, token, key.
    Secret,
    /// Old host name that should be replaced.
    Codename,
    /// Required frontmatter key missing.
    Frontmatter,
    /// Review date older than the limit.
    Review,
    /// Wikilink to nothing.
    DeadLink,
    /// Full docker compose copy in the body.
    Compose,
}

/// The display order of the checks, most urgent first.
pub const ORDER: [Id; 6] = [
    Id::Secret,
    Id::Codename,
    Id::Frontmatter,
    Id::DeadLink,
    Id::Compose,
    Id::Review,
];

impl Id {
    /// The name as in JSON, e.g. "dead-link".
    pub fn as_str(self) -> &'static str {
        match self {
            Id::Secret => "secret",
            Id::Codename => "codename",
            Id::Frontmatter => "frontmatter",
            Id::Review => "review",
            Id::DeadLink => "dead-link",
            Id::Compose => "compose",
        }
    }
}

/// One problem in one note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    /// An [`Id`], or the name Andon gives its rule, e.g. "docs.missing".
    pub rule: String,
    pub path: String,
    /// From 1.
    pub line: usize,
    /// Secrets are always masked.
    pub excerpt: String,
    /// E.g. "ZeroNAS→Regis", a missing key, a link target, age in days.
    pub detail: String,

    /// Only for findings from Andon.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The compose file, for a stack without a note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
}

impl Finding {
    pub(crate) fn new(rule: Id, path: &str, line: usize) -> Self {
        Self {
            rule: rule.as_str().to_owned(),
            path: path.to_owned(),
            line,
            excerpt: String::new(),
            detail: String::new(),
            id: String::new(),
            link: String::new(),
        }
    }
}

/// The findings of one rule, counted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    /// As in [`Finding`].
    pub rule: String,
    pub count: usize,
    pub paths: Vec<String>,
}

/// The result of a full check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub summary: Vec<Summary>,
    pub notes: usize,
    pub clean: usize,
    /// Share of notes without findings, 0..1.
    pub conformity: f64,
    pub checked: Timestamp,
}
