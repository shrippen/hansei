//! Secrets in a table whose head names what a column holds.
//!
//! ```text
//! | Dienst    | Passwort  |   ← head: column 2 holds secrets
//! |-----------|-----------|   ← rule
//! | Nextcloud | geheim123 |   ← found
//! ```

use std::iter;
use std::ops::Range;

use crate::{is_cell_secret, names_setting, patterns};

/// Where a line stands.
enum Place {
    /// Outside of a table; holds the line before, which may be a head.
    Before(Option<Range<usize>>),
    /// Below the head of a table; holds the columns with secrets.
    Table(Vec<usize>),
}

/// The secret cells of all columns whose head names a secret.
pub fn find(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut place = Place::Before(None);

    for line in lines(text) {
        let content = &text[line.clone()];
        if !content.contains('|') {
            place = Place::Before(None);
            continue;
        }

        match &mut place {
            Place::Before(Some(head)) if patterns::TABLE_RULE.is_match(content) => {
                place = Place::Table(secret_columns(text, &names(text, head.clone(), line)));
            }
            Place::Before(before) => *before = Some(line),
            // Another line of dashes is a row: `| - | - |`.
            Place::Table(secret) => {
                let (row, without_item) = readings(text, line);
                // Hiding a word too much is better than showing a password.
                for row in iter::once(row).chain(without_item) {
                    let held = secret.iter().filter_map(|&column| row.get(column));
                    out.extend(
                        held.filter(|cell| is_cell_secret(&text[(*cell).clone()]))
                            .cloned(),
                    );
                }
            }
        }
    }
    out
}

fn secret_columns(text: &str, names: &[Range<usize>]) -> Vec<usize> {
    let holds_secret = |name: &str| patterns::TABLE_KEY.is_match(name) && !names_setting(name);
    let columns = names.iter().enumerate();
    columns
        .filter(|(_, name)| holds_secret(&text[(*name).clone()]))
        .map(|(column, _)| column)
        .collect()
}

/// The cells of a head. A dash before it is a list item and no cell, if the rule below does
/// not count it either.
fn names(text: &str, head: Range<usize>, rule: Range<usize>) -> Vec<Range<usize>> {
    let width = cells(text, rule).len();
    let (names, without_item) = readings(text, head);
    match without_item {
        Some(inner) if names.len() != width => inner,
        _ => names,
    }
}

/// The cells of a row, and those without the first one if that may be a list item, as in
/// "- | Dienst | Passwort |".
fn readings(text: &str, row: Range<usize>) -> (Vec<Range<usize>>, Option<Vec<Range<usize>>>) {
    let item = patterns::ROW_ITEM.find(&text[row.clone()]);
    let inner = item.map(|item| cells(text, row.start + item.end() - 1..row.end));
    (cells(text, row), inner)
}

/// The lines of a text without their line ends.
fn lines(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut start = 0;
    text.split('\n').map(move |line| {
        let range = start..start + line.len();
        start = range.end + 1;
        range
    })
}

/// The cells of a row without markup around them. `\|` is no border: `[[Gitea\|Git]]`.
fn cells(text: &str, row: Range<usize>) -> Vec<Range<usize>> {
    // The marks of a quote stand before the row; behind it a ">" belongs to the value.
    let row = trim(text, row, char::is_whitespace);
    let marks = text[row.clone()].trim_start_matches(|c: char| c.is_whitespace() || c == '>');
    let row = row.end - marks.len()..row.end;
    let row = match text[row.clone()].strip_prefix('|') {
        Some(_) => row.start + 1..row.end,
        None => row,
    };

    let mut out = Vec::new();
    let mut start = row.start;
    let borders = text[row.clone()].match_indices('|');
    for (at, _) in borders.filter(|(at, _)| !text[row.start..row.start + at].ends_with('\\')) {
        out.push(start..row.start + at);
        start = row.start + at + 1;
    }
    out.push(start..row.end);

    let is_markup = |c: char| c.is_whitespace() || c == '`';
    out.into_iter()
        .map(|cell| trim(text, cell, is_markup))
        .collect()
}

fn trim(text: &str, range: Range<usize>, is_margin: impl Fn(char) -> bool) -> Range<usize> {
    let value = text[range.clone()].trim_end_matches(&is_margin);
    let start = range.start + value.len() - value.trim_start_matches(&is_margin).len();
    start..range.start + value.len()
}
