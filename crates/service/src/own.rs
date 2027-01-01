use std::collections::HashMap;

use hansei_batch::{Decision, File};
use hansei_diff::{Diff, Hunk};

/// Your text in place of one change: the change and how many lines you wrote.
pub struct OwnEdit {
    pub hunk: Hunk,
    pub lines: usize,
}

impl OwnEdit {
    /// The line of the new text where another change must start after your edit.
    fn moved(&self, hunk: &Hunk) -> usize {
        if hunk.new_start < self.hunk.new_start {
            return hunk.new_start;
        }
        hunk.new_start + self.lines - self.hunk.new_lines.len()
    }
}

/// Sets the decisions after your own edit. A change that is still there keeps its state. Your
/// text for one change counts as accepted; if it ran into another one, nobody can tell yours
/// from the AI's and everything new stays open. After an edit of the whole note (without
/// `edit`) everything new stays open too: the text does not say which lines you mean.
///
/// ```text
/// before:  A pending   B rejected   C pending      you edit A
/// after:   A' accepted B rejected   C pending
/// ```
pub fn decide_own(file: &mut File, before: &Diff, edit: Option<&OwnEdit>) {
    let diff = file.diff();
    let mut from: HashMap<&str, &str> = HashMap::new(); // new ID → the ID it had before
    let mut fresh = match edit {
        Some(_) => Decision::Accepted,
        None => Decision::Pending,
    };
    for old in &before.hunks {
        if edit.is_some_and(|edit| edit.hunk.id == old.id) {
            continue;
        }
        let Some(kept) = diff.hunks.iter().find(|hunk| is_same(hunk, old)) else {
            fresh = Decision::Pending;
            continue;
        };
        from.insert(&kept.id, &old.id);
        if edit.is_some_and(|edit| kept.new_start != edit.moved(old)) {
            fresh = Decision::Pending;
        }
    }

    // Read all states first: equal changes swap their numbered IDs.
    let states: Vec<(&str, Decision, Option<String>)> = diff
        .hunks
        .iter()
        .map(|hunk| match from.get(hunk.id.as_str()) {
            Some(old) => (
                hunk.id.as_str(),
                file.decision(old),
                file.reasons.get(*old).cloned(),
            ),
            None => (hunk.id.as_str(), fresh, None),
        })
        .collect();
    for (id, decision, reason) in states {
        file.decide(id, decision);
        match reason {
            Some(reason) => file.reasons.insert(id.to_owned(), reason),
            None => file.reasons.remove(id),
        };
    }
}

/// Compares by place and text; the ID alone does not tell equal changes apart.
fn is_same(a: &Hunk, b: &Hunk) -> bool {
    a.old_start == b.old_start && a.old_lines == b.old_lines && a.new_lines == b.new_lines
}
