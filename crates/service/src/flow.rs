//! The order of a review: what comes first, what comes next, what folds away. The front ends
//! only add what is on their screen: the current change and what you opened by hand.

use hansei_batch::{Batch, Decision, File, FileStatus};
use hansei_diff::{Row, RowKind};

use crate::HunkView;

/// The file to show when a batch opens: the first open one, else the first.
pub fn first_file(batch: &Batch) -> String {
    let next = next_file(batch, "");
    if !next.is_empty() {
        return next;
    }
    batch
        .files
        .first()
        .map(|file| file.path.clone())
        .unwrap_or_default()
}

/// The first open file other than the one just finished, empty if none is left.
pub fn next_file(batch: &Batch, after: &str) -> String {
    batch
        .files
        .iter()
        .find(|file| file.path != after && file.status == FileStatus::Open)
        .map(|file| file.path.clone())
        .unwrap_or_default()
}

/// The first open change of a file.
pub fn first_hunk(file: &File) -> usize {
    open_from(file, 0).unwrap_or(0)
}

/// The next open change after the given one. It starts over at the top; with none left it
/// stays. Example: open are 0 and 3; after 1 comes 3, after 3 comes 0.
pub fn next_hunk(file: &File, after: usize) -> usize {
    open_from(file, after + 1).unwrap_or(after)
}

fn open_from(file: &File, start: usize) -> Option<usize> {
    let hunks = &file.diff().hunks;
    (0..hunks.len())
        .map(|step| (start + step) % hunks.len())
        .find(|&at| file.decision(&hunks[at].id) == Decision::Pending)
}

/// Says per row with which changes it folds away: the row is hidden when all of them are
/// folded. An empty list never hides.
///
/// ```text
/// context          folds with change 0
/// header 0         stays
///   lines of 0     fold with change 0
/// context          folds with 0 and 1
/// header 1         folds with 0 and 1 when both have the same decision: one header for both
/// ```
pub fn folds(rows: &[Row], hunks: &[HunkView]) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); rows.len()];
    let mut last: Option<usize> = None;
    let mut waiting = 0; // first row whose following change is not known yet
    for (at, row) in rows.iter().enumerate() {
        let Ok(hunk) = usize::try_from(row.hunk) else {
            out[at].extend(last);
            continue;
        };
        if row.kind != RowKind::Hunk {
            out[at] = vec![hunk];
            continue;
        }

        for open in waiting..at {
            if rows[open].hunk < 0 {
                out[open].push(hunk);
            }
        }
        waiting = at;
        if let Some(last) = last.filter(|&last| hunks[last].state == hunks[hunk].state) {
            out[at] = vec![last, hunk];
        }
        last = Some(hunk);
    }
    out
}
