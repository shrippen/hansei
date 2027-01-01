//! Finds secrets in notes, masks them for display and swaps them for placeholders before text
//! leaves the machine.
//!
//! ```text
//! note text ──redact──▶ "Passwort: ⟦GEHEIM_1⟧" ──AI──▶ answer ──restore──▶ note text
//! ```

mod patterns;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard, PoisonError};

use regex::{Captures, Regex};

/// What a match looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// "Passwort: xyz", "API_KEY=xyz"
    KeyValue,
    /// Known token formats (sk-ant-…, ghp_…, AKIA…)
    Token,
    /// PEM private key blocks
    PrivateKey,
    /// <https://user:pass@host>
    UrlCreds,
    Jwt,
    /// "| Passwort | xyz |"
    Table,
}

impl Kind {
    /// The name a finding shows, e.g. "url-creds".
    pub fn as_str(self) -> &'static str {
        match self {
            Self::KeyValue => "key-value",
            Self::Token => "token",
            Self::PrivateKey => "private-key",
            Self::UrlCreds => "url-creds",
            Self::Jwt => "jwt",
            Self::Table => "table",
        }
    }
}

const MASK: &str = "•";
/// Dots for a line of a private key, whatever its length.
const KEY_LINE_DOTS: usize = 12;
const MIN_VALUE_LEN: usize = 4;

/// One secret value in a text, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// All secret values in a text, sorted and without overlaps.
pub fn find(text: &str) -> Vec<Match> {
    let mut out = Vec::new();
    let mut add = |range: Range<usize>, kind| {
        out.push(Match {
            start: range.start,
            end: range.end,
            kind,
        })
    };

    for (pattern, kind) in [
        (&patterns::PEM, Kind::PrivateKey),
        (&patterns::PUTTY, Kind::PrivateKey),
        (&patterns::TOKEN, Kind::Token),
        (&patterns::JWT, Kind::Jwt),
    ] {
        pattern.find_iter(text).for_each(|m| add(m.range(), kind));
    }
    for range in values(&patterns::URL_CREDS, text, 1) {
        if !patterns::REFERENCE.is_match(&text[range.clone()]) {
            add(range, Kind::UrlCreds);
        }
    }
    for range in key_values(text) {
        add(range, Kind::KeyValue);
    }
    for range in cells(text) {
        add(range, Kind::Table);
    }
    merge(out)
}

/// The ranges of one group in all matches.
fn values<'t>(
    pattern: &'t Regex,
    text: &'t str,
    group: usize,
) -> impl Iterator<Item = Range<usize>> + 't {
    pattern
        .captures_iter(text)
        .filter_map(move |found| found.get(group).map(|m| m.range()))
}

/// The secret values of all "key: value" lines. More keys may follow in the same line, e.g.
/// `Passwort: none, Token: geheim123`.
fn key_values(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = patterns::KEY_VALUE.captures(&text[at..]) {
        let (Some(whole), Some(key)) = (found.get(0), found.get(1)) else {
            break;
        };
        at += whole.end();
        if let Some(value) = key_value(text, key.as_str(), at) {
            at = value.end;
            out.push(value);
        }
    }
    out
}

/// The secret cells right of a key. The border behind a cell may be the one before the next key.
fn cells(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = patterns::TABLE.captures_at(text, at) {
        let (Some(row), Some(cell)) = (found.get(0), found.get(1)) else {
            break;
        };
        at = row.end() - 1;
        let value = cell.as_str().trim();
        if is_secret(value) && !value.contains(' ') {
            out.push(cell.range());
        }
    }
    out
}

/// The value of a "key: value" line, which starts at `from`, unless the key only names a
/// setting, e.g. `token_url`.
fn key_value(text: &str, key: &str, from: usize) -> Option<Range<usize>> {
    let key = key.trim();
    if patterns::SETTING_KEY.is_match(key) && !patterns::WEBHOOK.is_match(key) {
        return None;
    }
    let end = text[from..].find('\n').map_or(text.len(), |at| from + at);
    let range = line_value(text, from..end);
    is_secret(&text[range.clone()]).then_some(range)
}

fn is_secret(value: &str) -> bool {
    value.len() >= MIN_VALUE_LEN && !patterns::REFERENCE.is_match(value)
}

/// Narrows the rest of a line to the value: without a trailing " # comment" or table cell
/// border, without surrounding quotes. A value with spaces (app passwords) stays whole.
/// Example: `'hunter2'    # password` → hunter2.
fn line_value(text: &str, rest: Range<usize>) -> Range<usize> {
    let from = rest.start;
    let mut value = &text[rest];
    for border in [" #", " |"] {
        value = value.split(border).next().unwrap_or(value);
    }
    value = value.trim_end_matches([' ', '\t', '\r']);

    let end = from + value.len();
    let Some(quote) = value
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`'))
    else {
        return from..end;
    };
    let closing = value[1..].find(quote).map_or(end, |at| from + 1 + at);
    from + 1..closing
}

/// Sorts matches and joins those that overlap, so that nothing of either is left.
/// Example: in `key: RSA -----BEGIN …` the value ends with the line, the key goes on.
fn merge(mut found: Vec<Match>) -> Vec<Match> {
    found.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));
    let mut out: Vec<Match> = Vec::with_capacity(found.len());
    for m in found {
        match out.last_mut() {
            Some(last) if m.start < last.end => {
                if m.end > last.end {
                    (last.end, last.kind) = (m.end, m.kind);
                }
            }
            _ => out.push(m),
        }
    }
    out
}

/// The text with every secret replaced by what `with` says.
fn replace(text: &str, mut with: impl FnMut(&Match, &str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in find(text) {
        out.push_str(&text[last..m.start]);
        out.push_str(&with(&m, &text[m.start..m.end]));
        last = m.end;
    }
    out.push_str(&text[last..]);
    out
}

/// Replaces every secret character with a dot, for display.
/// Example: "Passwort: geheim123" → "Passwort: •••••••••".
/// A secret over several lines keeps their number, as a diff finds its lines by number.
pub fn mask(text: &str) -> String {
    replace(text, |m, value| {
        let dots = |line: &str| match m.kind {
            Kind::PrivateKey => KEY_LINE_DOTS,
            _ => line.chars().count(),
        };
        let lines = value.split('\n').map(|line| MASK.repeat(dots(line)));
        lines.collect::<Vec<_>>().join("\n")
    })
}

/// Swaps secrets for numbered placeholders and back. One `Redactor` serves a whole AI task,
/// so the same secret always gets the same placeholder.
#[derive(Default)]
pub struct Redactor {
    names: Mutex<Names>,
}

#[derive(Default)]
struct Names {
    by_value: HashMap<String, String>,
    by_name: HashMap<String, String>,
}

impl Names {
    fn name(&mut self, value: &str) -> String {
        if let Some(name) = self.by_value.get(value) {
            return name.clone();
        }
        let name = format!("⟦GEHEIM_{}⟧", self.by_value.len() + 1);
        self.by_value.insert(value.to_owned(), name.clone());
        self.by_name.insert(name.clone(), value.to_owned());
        name
    }

    fn restore(&self, text: &str) -> String {
        let original = |found: &Captures| {
            let value = self.by_name.get(&found[0]);
            value.map_or_else(|| found[0].to_owned(), String::clone)
        };
        let restored = patterns::PLACEHOLDER.replace_all(text, original);
        restored.into_owned()
    }
}

impl Redactor {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replaces the secrets in a text with placeholders.
    pub fn redact(&self, text: &str) -> String {
        let mut names = self.names();
        replace(text, |_, value| names.name(value))
    }

    /// The lines of a text without secrets. A secret over several lines (a private key) is
    /// hidden in each of them, so that a single line can be shown.
    pub fn redact_lines(&self, text: &str) -> Vec<String> {
        let mut names = self.names();
        let hidden = replace(text, |_, value| {
            let name = names.name(value);
            vec![name; value.split('\n').count()].join("\n")
        });
        // On its own a line may still show what the whole text hid from the patterns. Such a
        // value may hold a placeholder already; it is kept as it was.
        let mut line_alone = |line: &str| {
            replace(line, |_, value| {
                let original = names.restore(value);
                names.name(&original)
            })
        };
        hidden.split('\n').map(&mut line_alone).collect()
    }

    /// Puts the original values back where the AI kept a placeholder.
    pub fn restore(&self, text: &str) -> String {
        self.names().restore(text)
    }

    /// How many distinct secrets were replaced.
    pub fn count(&self) -> usize {
        self.names().by_value.len()
    }

    /// Whether the text holds a placeholder the AI invented.
    pub fn has_unknown(&self, text: &str) -> bool {
        let names = self.names();
        patterns::PLACEHOLDER
            .find_iter(text)
            .any(|m| !names.by_name.contains_key(m.as_str()))
    }

    fn names(&self) -> MutexGuard<'_, Names> {
        self.names.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
