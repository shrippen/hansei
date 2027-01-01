//! Layout of a comparison as rows for a UI.

use crate::hunks::Diff;
use crate::model::{Mode, Row, RowKind};
use crate::myers::Edit;
use crate::words::{plain, words};

/// Shows the whole file instead of a few lines around each hunk.
pub const ALL_CONTEXT: i64 = -1;

// The hunk number of rows that belong to none.
const NO_HUNK: i64 = -1;

impl Diff {
    /// Lays out the comparison. `context` is the number of unchanged lines around
    /// each hunk ([`ALL_CONTEXT`] shows everything).
    pub fn rows(&self, mode: Mode, context: i64) -> Vec<Row> {
        let visible = self.visible(context);
        let mut rows = Vec::new();
        let mut hidden = 0;
        let mut hunk = 0;
        let mut at = 0;

        for run in self.edits.chunk_by(|x, y| x.is_equal() == y.is_equal()) {
            let start = at;
            at += run.len();

            // One change block becomes a header plus aligned rows.
            if !run[0].is_equal() {
                flush_gap(&mut rows, &mut hidden);
                rows.push(Row {
                    kind: RowKind::Hunk,
                    hunk,
                    ..Row::default()
                });
                self.block_rows(run, hunk, mode, &mut rows);
                hunk += 1;
                continue;
            }

            for (edit, shown) in run.iter().zip(&visible[start..at]) {
                let Edit::Equal { a, b } = *edit else {
                    continue;
                };
                if !shown {
                    hidden += 1;
                    continue;
                }
                flush_gap(&mut rows, &mut hidden);
                rows.push(self.context_row(a, b));
            }
        }

        flush_gap(&mut rows, &mut hidden);
        rows
    }

    fn context_row(&self, a: usize, b: usize) -> Row {
        let text = plain(&self.old[a]);
        Row {
            kind: RowKind::Context,
            hunk: NO_HUNK,
            old_no: a + 1,
            new_no: b + 1,
            old: text.clone(),
            new: text,
            gap: 0,
        }
    }

    // Pairs deleted and inserted lines of one block.
    fn block_rows(&self, block: &[Edit], hunk: i64, mode: Mode, rows: &mut Vec<Row>) {
        let mut dels = Vec::new();
        let mut ins = Vec::new();
        for edit in block {
            match *edit {
                Edit::Delete { a } => dels.push(self.delete_row(a, hunk)),
                Edit::Insert { b } => ins.push(self.insert_row(b, hunk)),
                Edit::Equal { .. } => {}
            }
        }

        // Word highlights for the lines that have a partner.
        for (del, add) in dels.iter_mut().zip(ins.iter_mut()) {
            let (old, new) = (&self.old[del.old_no - 1], &self.new[add.new_no - 1]);
            (del.old, add.new) = words(old, new);
        }

        if mode == Mode::Unified {
            rows.append(&mut dels);
            rows.append(&mut ins);
            return;
        }

        // Side by side: a pair shares one row.
        let pairs = dels.len().min(ins.len());
        for (del, add) in dels.iter().zip(&ins) {
            rows.push(Row {
                kind: RowKind::Change,
                new_no: add.new_no,
                new: add.new.clone(),
                ..del.clone()
            });
        }
        rows.extend(dels.drain(pairs..));
        rows.extend(ins.drain(pairs..));
    }

    fn delete_row(&self, a: usize, hunk: i64) -> Row {
        Row {
            kind: RowKind::Delete,
            hunk,
            old_no: a + 1,
            old: plain(&self.old[a]),
            ..Row::default()
        }
    }

    fn insert_row(&self, b: usize, hunk: i64) -> Row {
        Row {
            kind: RowKind::Insert,
            hunk,
            new_no: b + 1,
            new: plain(&self.new[b]),
            ..Row::default()
        }
    }

    // Marks unchanged edits within `context` steps of a change.
    fn visible(&self, context: i64) -> Vec<bool> {
        if context == ALL_CONTEXT {
            return vec![true; self.edits.len()];
        }

        let reach = usize::try_from(context).unwrap_or(0);
        let mut visible = vec![false; self.edits.len()];
        for (i, edit) in self.edits.iter().enumerate() {
            if edit.is_equal() {
                continue;
            }
            let before = (0..i).rev().take(reach);
            for j in before.take_while(|&j| self.edits[j].is_equal()) {
                visible[j] = true;
            }
            let after = (i + 1..self.edits.len()).take(reach);
            for j in after.take_while(|&j| self.edits[j].is_equal()) {
                visible[j] = true;
            }
        }
        visible
    }
}

// Replaces the hidden lines collected so far by one gap row.
fn flush_gap(rows: &mut Vec<Row>, hidden: &mut usize) {
    if *hidden == 0 {
        return;
    }
    rows.push(Row {
        kind: RowKind::Gap,
        hunk: NO_HUNK,
        gap: *hidden,
        ..Row::default()
    });
    *hidden = 0;
}
