use serde::Deserialize;
use serde_json::{Value, json};

use crate::myers::{Edit, myers};
use crate::*;

const OLD_NOTE: &str = "---
tags: [IT]
---
# Nextcloud

## Zugang
Admin-Login über die Weboberfläche.
- Passwort: geheim123
- Port: 8080

## Backup
Restic nach B2.
";

const NEW_NOTE: &str = "---
tags: [IT]
Backup via: Borg
---
# Nextcloud

## Zugang
Admin-Login über die Weboberfläche.
- Passwort: siehe Vaultwarden: Nextcloud Admin

## Backup
Borg auf [[Borg Backup Server]].
";

const GOLDEN: &str = include_str!("../testdata/golden.json");

#[test]
fn hunks() {
    let diff = compare(OLD_NOTE, NEW_NOTE);
    assert!(diff.changed());
    assert_eq!(diff.hunks.len(), 3);
    assert_eq!(diff.hunks[0].heading, FRONTMATTER_HEADING);
    assert_eq!(diff.hunks[1].heading, "## Zugang");
    assert_eq!(diff.hunks[1].old_lines.len(), 2);
    assert_eq!(diff.hunks[1].new_lines.len(), 1);
    assert_eq!(diff.hunks[2].heading, "## Backup");
}

#[test]
fn apply_all_and_none() {
    let diff = compare(OLD_NOTE, NEW_NOTE);
    assert_eq!(diff.apply(|_| true), NEW_NOTE);
    assert_eq!(diff.apply(|_| false), OLD_NOTE);
}

#[test]
fn apply_some() {
    let got = compare(OLD_NOTE, NEW_NOTE).apply(|h| h.index == 2);
    assert!(got.contains("Borg auf"));
    assert!(!got.contains("Backup via"));
    assert!(got.contains("geheim123"));
}

#[test]
fn stable_ids() {
    let a = compare(OLD_NOTE, NEW_NOTE);
    // A revision that only changes the backup hunk keeps the other hunk IDs.
    let line = "Borg auf [[Borg Backup Server]].";
    let revised = NEW_NOTE.replacen(line, &format!("{line} Zeitplan: compose.yaml"), 1);
    let b = compare(OLD_NOTE, &revised);
    assert_eq!(a.hunks[0].id, b.hunks[0].id);
    assert_eq!(a.hunks[1].id, b.hunks[1].id);
    assert_ne!(a.hunks[2].id, b.hunks[2].id);
}

#[test]
fn split_rows_align_deletions() {
    let rows = compare(OLD_NOTE, NEW_NOTE).rows(Mode::Split, 1);
    let of = |kind| rows.iter().filter(move |r| r.kind == kind);
    assert_eq!(of(RowKind::Change).count(), 2);
    assert_eq!(of(RowKind::Delete).count(), 1);
    assert!(of(RowKind::Change).all(|r| r.old_no > 0 && r.new_no > 0));
    // A delete row has an empty right side (filler).
    assert!(of(RowKind::Delete).all(|r| r.new.is_empty() && r.new_no == 0));
}

#[test]
fn gap_rows() {
    let long = "x\n".repeat(50);
    let diff = compare(&format!("{long}a\n"), &format!("{long}b\n"));
    let rows = diff.rows(Mode::Split, 3);
    assert_eq!((rows[0].kind, rows[0].gap), (RowKind::Gap, 47));
    assert_eq!(diff.rows(Mode::Split, ALL_CONTEXT).len(), 52);
}

#[test]
fn word_segments() {
    let (old, new) = words("Backup über Restic nach B2.", "Backup über Borg nach B2.");
    assert_eq!((old.len(), new.len()), (3, 3));
    assert_eq!((old[1].text.as_str(), old[1].changed), ("Restic", true));
    assert_eq!(new[1].text, "Borg");
}

#[test]
fn rebase() {
    let diff = compare(OLD_NOTE, NEW_NOTE);
    let added = "# Nextcloud\n\nNeu eingefügter Absatz.\n";
    let current = OLD_NOTE.replacen("# Nextcloud\n", added, 1);
    let got = diff.rebase(&current, |h| h.index == 2).unwrap();
    assert!(got.contains("Neu eingefügter Absatz."));
    assert!(got.contains("Borg auf"));

    let conflict = OLD_NOTE.replacen("Restic nach B2.", "Restic nach S3.", 1);
    let err = diff.rebase(&conflict, |h| h.index == 2).unwrap_err();
    assert_eq!(err, Conflict);
    assert_eq!(err.to_string(), "diff: note changed, hunk no longer fits");
}

#[test]
fn new_file() {
    let diff = compare("", "# Neu\nText\n");
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(diff.apply(|_| true), "# Neu\nText\n");
}

#[test]
fn myers_round_trip() {
    let cases = [
        ("a b c a b b a", "c b a b a c"),
        ("", "x y"),
        ("x y", ""),
        ("same", "same"),
    ];
    for (old, new) in cases {
        let a: Vec<&str> = old.split_whitespace().collect();
        let b: Vec<&str> = new.split_whitespace().collect();
        let (mut got_a, mut got_b) = (Vec::new(), Vec::new());
        for edit in myers(&a, &b) {
            match edit {
                Edit::Equal { a: i, b: j } => {
                    got_a.push(a[i]);
                    got_b.push(b[j]);
                }
                Edit::Delete { a: i } => got_a.push(a[i]),
                Edit::Insert { b: j } => got_b.push(b[j]),
            }
        }
        assert_eq!((got_a, got_b), (a, b));
    }
}

#[test]
fn words_calm() {
    let (old, new) = words("Port: 8080.", "Port: 8081!");
    let mut all = old.iter().chain(&new);
    assert!(!all.any(|s| s.changed && (s.text == "." || s.text == "!")));

    // Unrelated lines get no word highlights.
    let (old, _) = words("ganz anders", "völlig neu");
    assert_eq!(old.len(), 1);
    assert!(!old[0].changed);
}

#[derive(Deserialize)]
struct Golden {
    cases: Vec<Value>,
    words: Vec<Value>,
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

// A hunk with the fields its JSON form leaves out, as the generator wrote it.
fn full_hunk(hunk: &Hunk) -> Value {
    let mut value = serde_json::to_value(hunk).unwrap();
    value["before"] = json!(hunk.before);
    value["after"] = json!(hunk.after);
    value["hasPrev"] = json!(hunk.has_prev);
    value["hasNext"] = json!(hunk.has_next);
    value
}

fn outcome(case: &Value) -> Value {
    let (old, new) = (text(case, "old"), text(case, "new"));
    let diff = compare(old, new);
    let current = text(case, "current");
    let even = |h: &Hunk| h.index.is_multiple_of(2);
    json!({
        "old": old,
        "new": new,
        "hunks": diff.hunks.iter().map(full_hunk).collect::<Vec<_>>(),
        "split3": diff.rows(Mode::Split, 3),
        "splitAll": diff.rows(Mode::Split, ALL_CONTEXT),
        "unified3": diff.rows(Mode::Unified, 3),
        "unifiedAll": diff.rows(Mode::Unified, ALL_CONTEXT),
        "apply": diff.apply(even),
        "current": current,
        "rebase": diff.rebase(current, even).ok(),
    })
}

// Output recorded from the Go implementation this crate replaces.
#[test]
fn golden() {
    let golden: Golden = serde_json::from_str(GOLDEN).unwrap();
    for (i, case) in golden.cases.iter().enumerate() {
        assert_eq!(outcome(case), *case, "case {i}");
    }
    for line in &golden.words {
        let (old, new) = (text(line, "old"), text(line, "new"));
        let (old_segs, new_segs) = words(old, new);
        let got = json!({"old": old, "new": new, "oldSegs": old_segs, "newSegs": new_segs});
        assert_eq!(got, *line);
    }
}

#[test]
fn stored_hunk_round_trip() {
    let hunk = compare("", "a\n").hunks.remove(0);
    let value = serde_json::to_value(&hunk).unwrap();
    assert_eq!(value["oldLines"], Value::Null);
    assert_eq!(serde_json::from_value::<Hunk>(value).unwrap(), hunk);
}
