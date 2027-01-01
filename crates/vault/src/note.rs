//! What the index knows of a note: its frontmatter, headings and links.

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde_norway::Value;
use sha2::{Digest, Sha256};

use crate::path;

const FENCE: &str = "---";
const HASH_BYTES: usize = 12;

static LINK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"!?\[\[([^\]\|#\^]+)(?:[#\^][^\]\|]*)?(?:\|[^\]]*)?\]\]").expect("fixed pattern")
});
/// A YAML date, with or without a time: "2026-8-30", "2026-08-30T10:00:00Z".
static DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^([0-9]{4})-([0-9]{1,2})-([0-9]{1,2})(?:[Tt ][0-9]{1,2}:[0-9]{1,2}:[0-9]{1,2}(?:\.[0-9]+)?(?:Z|[+-][0-9]{2}:[0-9]{2})?)?$")
        .expect("fixed pattern")
});

pub type Fields = BTreeMap<String, Value>;

/// One indexed Markdown file in an allowed folder.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub path: String,
    pub title: String,
    pub front: Fields,
    /// Index of the line after the closing "---", 0 without frontmatter.
    pub front_end: usize,
    pub headings: Vec<String>,
    pub links: Vec<String>,
    pub size: usize,
    pub hash: String,
}

impl Note {
    pub(crate) fn parse(rel: &str, content: &str) -> Self {
        let (front, front_end) = frontmatter(content);
        Self {
            path: rel.to_owned(),
            title: path::title(rel).to_owned(),
            front,
            front_end,
            headings: headings(content, front_end),
            links: links(content),
            size: content.len(),
            hash: hash(content),
        }
    }
}

/// A short fingerprint of a text, to notice a change behind a proposal's back.
pub fn hash(content: &str) -> String {
    Sha256::digest(content.as_bytes())
        .iter()
        .take(HASH_BYTES)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The YAML block at the start of a note and the index of the line after its closing fence
/// (0 when the note has none or it is no valid YAML).
pub fn frontmatter(content: &str) -> (Fields, usize) {
    let none = (Fields::new(), 0);
    let lines: Vec<&str> = content.split('\n').collect();
    if !is_fence(lines[0]) {
        return none;
    }
    let Some(close) = lines
        .iter()
        .skip(1)
        .position(|line| is_fence(line))
        .map(|at| at + 1)
    else {
        return none;
    };
    match serde_norway::from_str(&lines[1..close].join("\n")) {
        Ok(Value::Null) => (Fields::new(), close + 1),
        Ok(Value::Mapping(map)) if !map.iter().any(|(key, value)| is_odd(key, value)) => (
            map.into_iter()
                .map(|(key, value)| (front_string(&key), value))
                .collect(),
            close + 1,
        ),
        _ => none,
    }
}

/// Whether a list or block serves as a key, e.g. a template nobody filled in: `x: {{date}}`.
fn is_odd(key: &Value, value: &Value) -> bool {
    let nested = match value {
        Value::Mapping(map) => map.iter().any(|(key, value)| is_odd(key, value)),
        Value::Sequence(items) => items.iter().any(|item| is_odd(&Value::Null, item)),
        _ => false,
    };
    nested || matches!(key, Value::Mapping(_) | Value::Sequence(_))
}

fn is_fence(line: &str) -> bool {
    line.trim_end_matches(['\r', ' ']) == FENCE
}

/// A frontmatter value as text, e.g. a date or a list: `[IT, NAS]` → "IT, NAS".
pub fn front_string(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => day(text).unwrap_or_else(|| text.clone()),
        Value::Sequence(items) => items
            .iter()
            .map(front_string)
            .collect::<Vec<_>>()
            .join(", "),
        other => serde_norway::to_string(other)
            .map(|text| text.trim().to_owned())
            .unwrap_or_default(),
    }
}

/// The day of a date with a time, both parts with two digits: "2026-8-3 10:00:00" → "2026-08-03".
fn day(text: &str) -> Option<String> {
    let found = DATE.captures(text)?;
    Some(format!("{}-{:0>2}-{:0>2}", &found[1], &found[2], &found[3]))
}

/// The heading lines outside of code blocks.
fn headings(content: &str, front_end: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_code = false;
    for line in content.split('\n').skip(front_end).map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        let is_heading = line
            .split_once(' ')
            .is_some_and(|(mark, _)| !mark.is_empty() && mark.chars().all(|c| c == '#'));
        if !in_code && is_heading {
            out.push(line.to_owned());
        }
    }
    out
}

/// The wikilink targets of a text in order of appearance, each once.
pub fn links(content: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    LINK.captures_iter(content)
        .map(|found| {
            // In tables Obsidian escapes the alias pipe: [[target\|alias]].
            let target = found[1].trim();
            target
                .strip_suffix('\\')
                .unwrap_or(target)
                .trim()
                .to_owned()
        })
        .filter(|target| !target.is_empty() && seen.insert(target.clone()))
        .collect()
}
