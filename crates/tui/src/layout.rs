//! Blocks of styled lines: measuring, cutting, wrapping and putting them together.

use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::Paint;

pub type Lines = Vec<Line<'static>>;

const MORE: &str = "…";
const MIN_WRAP: usize = 8;

/// The cells a text takes, as ratatui draws it: one sign after the other, e.g. "👨‍👩‍👧" in two
/// cells, and none for a control character.
pub fn cells(text: &str) -> usize {
    text.graphemes(true).map(sign_cells).sum()
}

pub fn sign_cells(sign: &str) -> usize {
    if sign.contains(char::is_control) {
        0
    } else {
        sign.cell_width().into()
    }
}

/// Draws lines sign by sign. Not as a `Text`: that places a span by the width of the whole one
/// before it, which differs e.g. for Arabic, and covers its end.
pub fn paint(lines: &[Line], area: Rect, buffer: &mut Buffer) {
    for (row, line) in area.rows().zip(lines) {
        buffer.set_line(row.x, row.y, line, row.width);
    }
}

/// The cells a line takes.
pub fn line_cells(line: &Line) -> usize {
    line.spans.iter().map(|span| cells(&span.content)).sum()
}

/// The start of a text that fits into `width` cells, and how many it takes.
pub fn head(text: &str, width: usize) -> (&str, usize) {
    let mut used = 0;
    for (at, sign) in text.grapheme_indices(true) {
        let cells = sign_cells(sign);
        if used + cells > width {
            return (&text[..at], used);
        }
        used += cells;
    }
    (text, used)
}

/// Cuts a text to `width` cells; "…" shows that something is missing.
pub fn trunc(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if cells(text) <= width {
        return text.to_owned();
    }
    format!("{}{MORE}", head(text, width - 1).0)
}

/// A text cut or filled up to exactly `width` cells.
pub fn column(text: &str, width: usize) -> String {
    let text = trunc(text, width);
    let rest = width.saturating_sub(cells(&text));
    text + &" ".repeat(rest)
}

/// Breaks plain text at spaces.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(MIN_WRAP);
    let mut out: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match out.last_mut() {
            Some(line) if cells(line) + 1 + cells(word) <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => out.push(word.to_owned()),
        }
    }
    out.iter().map(|line| trunc(line, width)).collect()
}

/// Wrapped text in one style.
pub fn wrapped(text: &str, width: usize, style: Style) -> Lines {
    let lines = wrap(text, width).into_iter();
    lines.map(|line| style.paint(line).into()).collect()
}

/// A line cut or filled up to exactly `width` cells.
pub fn fill(line: Line<'static>, width: usize) -> Line<'static> {
    let mut room = width;
    let mut spans = Vec::new();
    for span in line.spans {
        let (text, used) = head(&span.content, room);
        if !text.is_empty() {
            spans.push(Span::styled(text.to_owned(), span.style));
        }
        let is_cut = text.len() < span.content.len();
        room -= used;
        if is_cut {
            break;
        }
    }
    if room > 0 {
        spans.push(" ".repeat(room).into());
    }
    spans.into()
}

/// A block of exactly `width` × `height` cells.
pub fn fit(lines: Lines, width: usize, height: usize) -> Lines {
    let empty = std::iter::repeat_with(Line::default);
    let lines = lines.into_iter().chain(empty).take(height);
    lines.map(|line| fill(line, width)).collect()
}

/// A line in the middle of `width` cells.
pub fn center(line: Line<'static>, width: usize) -> Line<'static> {
    let left = width.saturating_sub(line_cells(&line)) / 2;
    let mut spans = vec![Span::raw(" ".repeat(left))];
    spans.extend(line.spans);
    fill(spans.into(), width)
}

/// Blocks of the same height side by side.
pub fn beside(blocks: Vec<Lines>) -> Lines {
    let height = blocks.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = vec![Line::default(); height];
    for block in blocks {
        for (line, part) in out.iter_mut().zip(block) {
            line.spans.extend(part.spans);
        }
    }
    out
}

/// The two ends of a line, apart as far as `width` allows.
pub fn spread(left: Vec<Span<'static>>, right: Span<'static>, width: usize) -> Line<'static> {
    let mut line = Line::from(left);
    let gap = width
        .saturating_sub(line_cells(&line) + cells(&right.content))
        .max(1);
    line.spans.push(" ".repeat(gap).into());
    line.spans.push(right);
    line
}

/// A frame of `width` cells around lines.
pub fn boxed(lines: Lines, width: usize, style: Style) -> Lines {
    let inner = width.saturating_sub(4);
    let rule = "─".repeat(inner + 2);
    let mut out = vec![style.paint(format!("┌{rule}┐")).into()];
    for line in lines {
        let mut spans = vec![style.paint("│ ")];
        spans.extend(fill(line, inner).spans);
        spans.push(style.paint(" │"));
        out.push(spans.into());
    }
    out.push(style.paint(format!("└{rule}┘")).into());
    out
}

/// Flows lines into as many columns as needed.
pub fn columns(lines: Lines, width: usize, height: usize) -> Lines {
    if lines.len() <= height || height == 0 {
        return lines;
    }
    let count = lines.len().div_ceil(height);
    let part = |chunk: &[Line<'static>]| fit(chunk.to_vec(), width / count, height);
    beside(lines.chunks(height).map(part).collect())
}

/// The parts that are not empty, joined.
pub fn joined<S: AsRef<str>>(parts: &[S], between: &str) -> String {
    let parts = parts.iter().map(AsRef::as_ref);
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty()).collect();
    parts.join(between)
}
