//! Word by word comparison of two lines.

use std::sync::LazyLock;

use regex::Regex;

use crate::model::Seg;
use crate::myers::{Edit, myers};

// Letters and decimal digits only: std's is_alphabetic and is_numeric also accept
// marks, "²" or "Ⅻ", which would change the highlights.
static WORD_CHAR: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"[\p{L}\p{Nd}]").ok());

/// What a character belongs to when a line is split.
#[derive(Clone, Copy, PartialEq)]
enum Class {
    Word,
    Space,
    Punct,
}

impl Class {
    fn of(c: char) -> Class {
        if c == '_' || has_word(c.encode_utf8(&mut [0; 4])) {
            return Class::Word;
        }
        if c.is_whitespace() {
            return Class::Space;
        }
        Class::Punct
    }
}

/// Diffs two lines word by word. Lone punctuation changes are not highlighted, and a
/// line without any word in common gets no word highlights at all.
pub fn words(old_line: &str, new_line: &str) -> (Vec<Seg>, Vec<Seg>) {
    let (old, new) = raw_segs(old_line, new_line);
    if !shares_word(&old) {
        return (plain(old_line), plain(new_line));
    }
    (calm(old), calm(new))
}

/// A whole line as one unchanged segment.
pub(crate) fn plain(line: &str) -> Vec<Seg> {
    if line.is_empty() {
        return Vec::new();
    }
    vec![Seg {
        text: line.to_string(),
        changed: false,
    }]
}

// Whether the text holds a letter or digit.
fn has_word(text: &str) -> bool {
    WORD_CHAR.as_ref().is_some_and(|re| re.is_match(text))
}

fn shares_word(segs: &[Seg]) -> bool {
    segs.iter().any(|s| !s.changed && has_word(&s.text))
}

// Unmarks changed segments that are only punctuation or space, then merges neighbours.
fn calm(segs: Vec<Seg>) -> Vec<Seg> {
    let mut out = Vec::new();
    for mut seg in segs {
        seg.changed = seg.changed && has_word(&seg.text);
        add_seg(&mut out, seg);
    }
    out
}

fn raw_segs(old_line: &str, new_line: &str) -> (Vec<Seg>, Vec<Seg>) {
    let (a, b) = (tokens(old_line), tokens(new_line));
    let (mut old, mut new) = (Vec::new(), Vec::new());

    let seg = |text: &str, changed| Seg {
        text: text.to_string(),
        changed,
    };
    for edit in myers(&a, &b) {
        match edit {
            Edit::Equal { a: i, b: j } => {
                add_seg(&mut old, seg(a[i], false));
                add_seg(&mut new, seg(b[j], false));
            }
            Edit::Delete { a: i } => add_seg(&mut old, seg(a[i], true)),
            Edit::Insert { b: j } => add_seg(&mut new, seg(b[j], true)),
        }
    }
    (old, new)
}

// Appends a segment, joined to the last one if both are marked alike.
fn add_seg(segs: &mut Vec<Seg>, seg: Seg) {
    match segs.last_mut() {
        Some(last) if last.changed == seg.changed => last.text.push_str(&seg.text),
        _ => segs.push(seg),
    }
}

// Splits a line into words, whitespace runs and single punctuation characters.
fn tokens(line: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut last = None;

    for (at, c) in line.char_indices() {
        let class = Class::of(c);
        if at > start && (last != Some(class) || class == Class::Punct) {
            out.push(&line[start..at]);
            start = at;
        }
        last = Some(class);
    }

    if start < line.len() {
        out.push(&line[start..]);
    }
    out
}
