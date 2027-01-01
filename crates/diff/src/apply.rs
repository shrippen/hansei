//! Building texts from accepted hunks.

use crate::hunks::Diff;
use crate::lines::{Ending, join_lines, split_lines};
use crate::model::Hunk;

/// A hunk cannot be placed in a note that changed since the proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("diff: note changed, hunk no longer fits")]
pub struct Conflict;

impl Diff {
    /// The new text from old, taking the new lines only for accepted hunks.
    pub fn apply(&self, accepted: impl Fn(&Hunk) -> bool) -> String {
        self.apply_with(|h| {
            if accepted(h) {
                return h.new_lines.clone();
            }
            h.old_lines.clone()
        })
    }

    /// A text from old where each hunk is replaced by the lines `lines` returns.
    pub fn apply_with(&self, lines: impl Fn(&Hunk) -> Vec<String>) -> String {
        let mut out = Vec::new();
        let mut copied = 0;
        for hunk in &self.hunks {
            out.extend_from_slice(&self.old[copied..hunk.old_start]);
            out.extend(lines(hunk));
            copied = hunk.old_start + hunk.old_lines.len();
        }
        out.extend_from_slice(&self.old[copied..]);

        // A new file ends with a newline.
        let ending = if self.old.is_empty() {
            Ending::Newline
        } else {
            self.old_ending
        };
        join_lines(&out, ending)
    }

    /// Applies accepted hunks to `current`, a text that changed since the diff was made.
    /// Each hunk must still find its old lines (and anchor lines) exactly once.
    pub fn rebase(
        &self,
        current: &str,
        accepted: impl Fn(&Hunk) -> bool,
    ) -> Result<String, Conflict> {
        let (mut lines, ending) = split_lines(current);
        let places = self
            .hunks
            .iter()
            .filter(|h| accepted(h))
            .map(|h| Ok((locate(&lines, h)?, h)))
            .collect::<Result<Vec<_>, Conflict>>()?;

        let overlaps = places
            .windows(2)
            .any(|w| w[0].0 + w[0].1.old_lines.len() > w[1].0);
        if overlaps {
            return Err(Conflict);
        }

        // Apply from the bottom so earlier indexes stay valid.
        for (at, hunk) in places.into_iter().rev() {
            let end = at + hunk.old_lines.len();
            lines.splice(at..end, hunk.new_lines.iter().cloned());
        }
        Ok(join_lines(&lines, ending))
    }
}

// The unique position of a hunk's old lines (with anchors) in lines.
fn locate(lines: &[String], hunk: &Hunk) -> Result<usize, Conflict> {
    let last = lines
        .len()
        .checked_sub(hunk.old_lines.len())
        .ok_or(Conflict)?;
    let mut found = (0..=last).filter(|&at| matches_at(lines, hunk, at));
    match (found.next(), found.next()) {
        (Some(at), None) => Ok(at),
        _ => Err(Conflict),
    }
}

fn matches_at(lines: &[String], hunk: &Hunk, at: usize) -> bool {
    let end = at + hunk.old_lines.len();
    if lines[at..end] != hunk.old_lines[..] {
        return false;
    }
    if hunk.has_next && lines.get(end) != Some(&hunk.after) {
        return false;
    }
    if hunk.has_prev {
        return at > 0 && lines[at - 1] == hunk.before;
    }
    at == 0
}
