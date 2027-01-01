//! Secrets in a table whose head names what a column holds.
//!
//! ```text
//! | Dienst    | Passwort  |   ← head: column 2 holds secrets
//! |-----------|-----------|   ← rule
//! | Nextcloud | geheim123 |   ← found
//! ```

use std::ops::Range;

use crate::{is_cell_secret, names_setting, patterns};

/// The secret cells of all columns whose head names a secret.
pub fn find(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut head: Option<Range<usize>> = None;
    // Which columns of the current table hold secrets; empty outside of a table.
    let mut secret: Vec<usize> = Vec::new();

    for line in lines(text) {
        let content = &text[line.clone()];
        if !content.contains('|') {
            (head, secret) = (None, Vec::new());
            continue;
        }

        if patterns::TABLE_RULE.is_match(content) {
            let names = head.take().map(|head| cells(text, head));
            secret = names.map_or_else(Vec::new, |names| secret_columns(text, &names));
            continue;
        }

        if !secret.is_empty() {
            let row = cells(text, line.clone());
            let held = secret.iter().filter_map(|&column| row.get(column));
            out.extend(
                held.filter(|cell| is_cell_secret(&text[(*cell).clone()]))
                    .cloned(),
            );
        }
        head = Some(line);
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
    let row = trim(text, row, |c| c.is_whitespace() || c == '>');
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
