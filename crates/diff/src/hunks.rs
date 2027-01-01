//! The line comparison and its grouping into hunks.

use std::collections::HashMap;

use sha2::{Digest, Sha256};

use crate::lines::{Ending, split_lines};
use crate::model::Hunk;
use crate::myers::{Edit, myers};

/// Labels hunks inside the frontmatter block.
pub const FRONTMATTER_HEADING: &str = "---";

const FRONTMATTER_FENCE: &str = "---";

// Bytes of the hash kept in a hunk ID.
const ID_BYTES: usize = 5;

/// The full comparison of two texts.
#[derive(Debug, Clone)]
pub struct Diff {
    pub hunks: Vec<Hunk>,
    pub(crate) old: Vec<String>,
    pub(crate) new: Vec<String>,
    pub(crate) edits: Vec<Edit>,
    pub(crate) old_ending: Ending,
}

/// Diffs `old` against `new`.
pub fn compare(old: &str, new: &str) -> Diff {
    let (old, old_ending) = split_lines(old);
    let (new, _) = split_lines(new);
    let mut diff = Diff {
        edits: myers(&old, &new),
        hunks: Vec::new(),
        old,
        new,
        old_ending,
    };
    diff.hunks = diff.find_hunks();
    diff
}

impl Diff {
    /// Whether the texts differ in any line.
    pub fn changed(&self) -> bool {
        !self.hunks.is_empty()
    }

    // Groups the edit script into runs of non-equal steps.
    fn find_hunks(&self) -> Vec<Hunk> {
        let mut out = Vec::new();
        let mut seen = HashMap::new();
        let front = front_end(&self.old);
        let (mut old_pos, mut new_pos) = (0, 0);

        for run in self.edits.chunk_by(|x, y| x.is_equal() == y.is_equal()) {
            if !run[0].is_equal() {
                let mut hunk = self.hunk_at(run, old_pos, new_pos);
                hunk.index = out.len();
                hunk.heading = heading(&self.old, old_pos, front);
                hunk.id = hunk_id(&hunk, &mut seen);
                out.push(hunk);
            }

            // Where the next run starts.
            for edit in run {
                match *edit {
                    Edit::Equal { a, b } => (old_pos, new_pos) = (a + 1, b + 1),
                    Edit::Delete { a } => old_pos = a + 1,
                    Edit::Insert { b } => new_pos = b + 1,
                }
            }
        }
        out
    }

    // The lines and anchors of one block of changes.
    fn hunk_at(&self, block: &[Edit], old_start: usize, new_start: usize) -> Hunk {
        let mut old_lines = Vec::new();
        let mut new_lines = Vec::new();
        for edit in block {
            match *edit {
                Edit::Delete { a } => old_lines.push(self.old[a].clone()),
                Edit::Insert { b } => new_lines.push(self.new[b].clone()),
                Edit::Equal { .. } => {}
            }
        }

        let prev = old_start.checked_sub(1).map(|i| &self.old[i]);
        let next = self.old.get(old_start + old_lines.len());
        Hunk {
            id: String::new(),
            index: 0,
            old_start,
            old_lines,
            new_start,
            new_lines,
            before: prev.cloned().unwrap_or_default(),
            after: next.cloned().unwrap_or_default(),
            has_prev: prev.is_some(),
            has_next: next.is_some(),
            heading: String::new(),
        }
    }
}

// Stable across versions as long as the change and its anchor line stay the same,
// so a decision survives a revision that leaves the hunk untouched. Repeats get "-2", "-3".
fn hunk_id(hunk: &Hunk, seen: &mut HashMap<String, usize>) -> String {
    let key = format!(
        "{}\x1e{}\x1f{}",
        hunk.before,
        hunk.old_lines.join("\n"),
        hunk.new_lines.join("\n")
    );
    let sum = Sha256::digest(key.as_bytes());
    let hex: String = sum[..ID_BYTES].iter().map(|b| format!("{b:02x}")).collect();
    let id = format!("h{hex}");

    let count = seen.entry(id.clone()).or_insert(0);
    *count += 1;
    if *count > 1 {
        return format!("{id}-{count}");
    }
    id
}

// The index after the frontmatter block, 0 without one.
fn front_end(lines: &[String]) -> usize {
    let fence = |line: &String| line.trim() == FRONTMATTER_FENCE;
    if !lines.first().is_some_and(fence) {
        return 0;
    }
    lines.iter().skip(1).position(fence).map_or(0, |i| i + 2)
}

// The Markdown heading at or above line i.
fn heading(lines: &[String], i: usize, front: usize) -> String {
    if i < front {
        return FRONTMATTER_HEADING.to_string();
    }
    let end = lines.len().min(i + 1);
    lines[front.min(end)..end]
        .iter()
        .rev()
        .map(|line| line.trim())
        .find(|line| is_heading(line))
        .unwrap_or_default()
        .to_string()
}

// "## Title" is a heading, "#tag" and "#tag text" are not.
fn is_heading(line: &str) -> bool {
    line.starts_with('#')
        && line
            .split_once(' ')
            .is_some_and(|(marks, _)| marks.trim_matches('#').is_empty())
}
