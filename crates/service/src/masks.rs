//! Hides secrets in what the front ends show.

use hansei_diff::{Mode, Row, RowKind, Seg, compare, words};
use hansei_redact::mask;

use crate::Layout;

const DEFAULT_CONTEXT: i64 = 3;

pub const DEFAULT_LAYOUT: Layout = Layout {
    mode: Mode::Split,
    context: DEFAULT_CONTEXT,
};

impl Layout {
    /// The context with 0 as the usual number.
    pub(crate) fn lines(self) -> i64 {
        if self.context == 0 {
            DEFAULT_CONTEXT
        } else {
            self.context
        }
    }
}

/// The rows between two texts without secrets.
pub fn compared(old: &str, new: &str, layout: Layout) -> Vec<Row> {
    mask_rows(
        compare(old, new).rows(layout.mode, layout.lines()),
        old,
        new,
    )
}

/// Hides secret values in the rows. Lines are masked in the context of the whole text, so
/// secrets over several lines (private keys) are caught too.
pub fn mask_rows(rows: Vec<Row>, old: &str, new: &str) -> Vec<Row> {
    let (old, new) = (mask(old), mask(new));
    let old: Vec<&str> = old.split('\n').collect();
    let new: Vec<&str> = new.split('\n').collect();
    rows.into_iter()
        .map(|row| mask_row(row, &old, &new))
        .collect()
}

fn mask_row(mut row: Row, old: &[&str], new: &[&str]) -> Row {
    let was = masked_line(old, row.old_no, &row.old);
    let is = masked_line(new, row.new_no, &row.new);
    if was.is_none() && is.is_none() {
        return row;
    }
    if row.kind == RowKind::Change {
        let was = was.map_or_else(|| joined(&row.old), str::to_owned);
        let is = is.map_or_else(|| joined(&row.new), str::to_owned);
        (row.old, row.new) = words(&was, &is);
        return row;
    }

    let whole = |text: &str, changed| {
        vec![Seg {
            text: text.to_owned(),
            changed,
        }]
    };
    if let Some(text) = was {
        row.old = whole(text, row.kind == RowKind::Delete);
    }
    if let Some(text) = is {
        row.new = whole(text, row.kind == RowKind::Insert);
    }
    row
}

/// The masked text of a line (from 1), if it differs from what the row shows.
fn masked_line<'a>(lines: &[&'a str], number: usize, shown: &[Seg]) -> Option<&'a str> {
    let line = lines.get(number.checked_sub(1)?)?;
    (*line != joined(shown)).then_some(*line)
}

fn joined(segs: &[Seg]) -> String {
    segs.iter().map(|seg| seg.text.as_str()).collect()
}
