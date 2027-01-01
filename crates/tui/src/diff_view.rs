//! Turns the rows of a comparison into terminal lines. In split mode every row wraps so that
//! both sides get the same height, and a side without a line is hatched. That keeps old and
//! new beside each other while you scroll, deletions included.

use hansei_batch::Decision;
use hansei_diff::{Mode, Row, RowKind, Seg};
use hansei_service::{FileView, HunkView};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use crate::layout::{Lines, cells, center, head, joined, spread, wrapped};
use crate::model::Model;
use crate::theme::Paint;

const NUMBER: usize = 4;
/// "1234 + "
const GUTTER: usize = NUMBER + 3;
const HATCH: &str = "╱";
const TAB: &str = "    ";
const MIN_TEXT: usize = 4;
const REASON_INDENT: usize = 4;

/// The lines of a file.
pub struct Drawn {
    pub lines: Lines,
    /// Line of each change's header; None: it shares the one of its neighbour.
    pub heads: Vec<Option<usize>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Old,
    New,
}

/// One side of a row, ready to wrap.
struct Half<'a> {
    number: usize,
    segs: &'a [Seg],
    sign: &'static str,
    plain: Style,
    word: Style,
}

impl Model {
    /// A file under review: folded changes show only their header.
    pub fn draw_file(&self, file: &FileView, width: usize) -> Drawn {
        let (hidden, group) = self.fold_rows(file);
        let mut lines = Lines::new();
        let mut heads = vec![None; file.hunks.len()];
        for (row, is_hidden) in file.rows.iter().zip(hidden) {
            if is_hidden {
                continue;
            }
            if row.kind != RowKind::Hunk {
                lines.extend(self.draw_row(row, file.mode, width));
                continue;
            }
            let Some(at) = usize::try_from(row.hunk)
                .ok()
                .filter(|at| *at < heads.len())
            else {
                continue;
            };
            heads[at] = Some(lines.len());
            lines.extend(self.hunk_head(file, at, group[at], width));
        }
        Drawn { lines, heads }
    }

    /// A comparison side by side, without headers.
    pub fn draw_rows(&self, rows: &[Row], width: usize) -> Lines {
        let rows = rows.iter().filter(|row| row.kind != RowKind::Hunk);
        rows.flat_map(|row| self.draw_row(row, Mode::Split, width))
            .collect()
    }

    fn draw_row(&self, row: &Row, mode: Mode, width: usize) -> Lines {
        if row.kind == RowKind::Gap {
            let text = self.st.dim.paint(self.t("gap", &[&row.gap]));
            return vec![center(text.into(), width)];
        }
        if mode == Mode::Unified {
            let side = if row.kind == RowKind::Delete {
                Side::Old
            } else {
                Side::New
            };
            return self.draw_half(&self.half(row, side), width);
        }

        let left_width = width.saturating_sub(1) / 2;
        let right_width = width.saturating_sub(1 + left_width);
        let side = |side, width| {
            let half = self.half(row, side);
            if half.number == 0 {
                Lines::new()
            } else {
                self.draw_half(&half, width)
            }
        };
        let (left, right) = (side(Side::Old, left_width), side(Side::New, right_width));
        let height = left.len().max(right.len());
        let line = |at: usize| -> Line<'static> {
            let mut spans = Self::part(&left, at, || self.blank(row, Side::Old, left_width));
            spans.push(self.st.border.paint("│"));
            spans.extend(Self::part(&right, at, || {
                self.blank(row, Side::New, right_width)
            }));
            spans.into()
        };
        (0..height).map(line).collect()
    }

    fn part(
        lines: &[Line<'static>],
        at: usize,
        blank: impl Fn() -> Span<'static>,
    ) -> Vec<Span<'static>> {
        let line = lines.get(at);
        line.map_or_else(|| vec![blank()], |line| line.spans.clone())
    }

    fn half<'a>(&self, row: &'a Row, side: Side) -> Half<'a> {
        let st = &self.st;
        let (number, segs) = match side {
            Side::Old => (row.old_no, row.old.as_slice()),
            Side::New => (row.new_no, row.new.as_slice()),
        };
        let (sign, plain, word) = match (side, row.kind) {
            (_, RowKind::Context) => (" ", st.muted, st.muted),
            (Side::Old, _) => ("-", st.del, st.del_word),
            (Side::New, _) => ("+", st.add, st.add_word),
        };
        Half {
            number,
            segs,
            sign,
            plain,
            word,
        }
    }

    /// Number, sign and text, wrapped to `width` cells.
    fn draw_half(&self, half: &Half, width: usize) -> Lines {
        let text_width = width.saturating_sub(GUTTER).max(MIN_TEXT);
        let mut rows: Vec<Vec<Span>> = vec![Vec::new()];
        let mut used = 0;
        for seg in half.segs {
            let style = if seg.changed { half.word } else { half.plain };
            let text = visible(&seg.text);
            let mut rest = text.as_str();
            while let Some(next) = rest.graphemes(true).next() {
                if used + cells(next) > text_width {
                    rows.last_mut()
                        .into_iter()
                        .for_each(|row| row.push(" ".repeat(text_width - used).into()));
                    rows.push(Vec::new());
                    used = 0;
                }
                let (mut part, mut taken) = head(rest, text_width - used);
                if part.is_empty() {
                    // A sign wider than the row, e.g. many joined consonants: in pieces.
                    part = next
                        .split_at(next.chars().next().map_or(0, char::len_utf8))
                        .0;
                    taken = cells(part);
                }
                rows.last_mut()
                    .into_iter()
                    .for_each(|row| row.push(style.paint(part)));
                used += taken;
                rest = &rest[part.len()..];
            }
        }
        rows.last_mut()
            .into_iter()
            .for_each(|row| row.push(" ".repeat(text_width - used).into()));

        let number = format!("{:>NUMBER$} ", half.number);
        let first = vec![
            self.st.dim.paint(number),
            half.plain.paint(half.sign),
            " ".into(),
        ];
        let mut starts = std::iter::once(first).chain(std::iter::repeat_with(|| {
            vec![Span::raw(" ".repeat(GUTTER))]
        }));
        rows.into_iter()
            .map(|row| {
                let mut spans = starts.next().unwrap_or_default();
                spans.extend(row);
                spans.into()
            })
            .collect()
    }

    /// The filler of a missing side: hatched beside a deletion or insertion, else empty.
    fn blank(&self, row: &Row, side: Side, width: usize) -> Span<'static> {
        let is_missing = matches!(
            (side, row.kind),
            (Side::Old, RowKind::Insert) | (Side::New, RowKind::Delete)
        );
        if is_missing {
            self.st.border.paint(HATCH.repeat(width))
        } else {
            " ".repeat(width).into()
        }
    }

    /// A change that shows only its header; the current one is always open.
    fn is_folded(&self, file: &FileView, at: usize) -> bool {
        at != self.hunk && file.hunks.get(at).is_some_and(|hunk| hunk.folded)
    }

    /// Applies the folds of the core to the current change: which rows are hidden, and for how
    /// many neighbouring changes a header stands (0: it has none of its own).
    fn fold_rows(&self, file: &FileView) -> (Vec<bool>, Vec<usize>) {
        let mut hidden = Vec::with_capacity(file.rows.len());
        let mut group = vec![0; file.hunks.len()];
        let mut leader = 0;
        for (at, row) in file.rows.iter().enumerate() {
            let folds = file.folds.get(at).map(Vec::as_slice).unwrap_or_default();
            let is_hidden = !folds.is_empty() && folds.iter().all(|h| self.is_folded(file, *h));
            hidden.push(is_hidden);
            if row.kind != RowKind::Hunk {
                continue;
            }
            if !is_hidden {
                leader = usize::try_from(row.hunk).unwrap_or(0);
            }
            if let Some(count) = group.get_mut(leader) {
                *count += 1;
            }
        }
        (hidden, group)
    }

    /// The bar above a change: number, heading, reason and state. Folded neighbours with the
    /// same decision share one.
    fn hunk_head(&self, file: &FileView, at: usize, group: usize, width: usize) -> Lines {
        let st = &self.st;
        let (hunk, total) = (&file.hunks[at], file.hunks.len());
        let mark = if at == self.hunk { "▌ " } else { "  " };
        let name = if group > 1 {
            self.t("hunkRange", &[&(at + 1), &(at + group), &total])
        } else {
            self.t("hunk", &[&(at + 1), &total])
        };
        let mut title = vec![st.key.paint(mark), st.strong.paint(name)];
        if !hunk.heading.is_empty() && group == 1 {
            title.push(st.dim.paint(format!(" · {}", hunk.heading)));
        }
        // The header speaks for its folded neighbours too.
        let neighbours = file.hunks.iter().skip(at).take(group.max(1));
        let comments: usize = neighbours.map(|h| h.feedback).sum();
        if comments > 0 {
            title.push(st.info.paint(format!(" · ◆{comments}")));
        }
        let mut out = vec![spread(title, self.state_chip(hunk.state), width)];
        if self.is_folded(file, at) {
            return out;
        }

        let indent = " ".repeat(REASON_INDENT);
        for mut line in wrapped(&why(hunk), width.saturating_sub(REASON_INDENT), st.muted) {
            line.spans.insert(0, indent.clone().into());
            out.push(line);
        }
        out
    }

    fn state_chip(&self, state: Decision) -> Span<'static> {
        let label = self.t(&format!("state.{}", state.as_str()), &[]);
        match state {
            Decision::Accepted => self.st.ok.paint(format!("● {label}")),
            Decision::Rejected => self.st.fail.paint(format!("✗ {label}")),
            Decision::Pending => self.st.dim.paint(format!("○ {label}")),
        }
    }
}

/// A text as the diff shows it: control characters as their picture, e.g. "␛", or nobody would
/// see that a note holds them.
fn visible(text: &str) -> String {
    const PICTURES: u32 = 0x2400;
    const DELETE: char = '\u{7f}';
    const OTHER: char = '\u{fffd}';
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\t' => out.push_str(TAB),
            DELETE => out.push('␡'),
            c if c.is_ascii_control() => {
                out.extend(char::from_u32(PICTURES + u32::from(c)));
            }
            c if c.is_control() => out.push(OTHER),
            c => out.push(c),
        }
    }
    out
}

/// Why a change is proposed, the rule behind it and why you rejected it.
fn why(hunk: &HunkView) -> String {
    let rule = match hunk.rule.as_str() {
        "" => String::new(),
        rule => format!("{rule} (i)"),
    };
    let rejected = match hunk.rejected.as_str() {
        "" => String::new(),
        reason => format!("✗ {reason}"),
    };
    joined(&[&hunk.reason, &rule, &rejected], " · ")
}
