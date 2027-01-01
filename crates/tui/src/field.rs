//! Text you type: one line at the bottom or the area of a new task.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use crate::layout::{Lines, sign_cells};
use crate::theme::Paint;

const MAX_CHARS: usize = 4000;
const SECRET: char = '*';

/// A text with a cursor.
#[derive(Default)]
pub struct Field {
    text: String,
    /// Where the cursor is, in bytes.
    at: usize,
    /// Cells of a row when it was last drawn; up and down need it.
    width: usize,
    pub is_secret: bool,
}

impl Field {
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text; the cursor goes to its end.
    pub fn set(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        self.at = self.text.len();
    }

    pub fn insert(&mut self, text: &str) {
        let room = MAX_CHARS.saturating_sub(self.text.chars().count());
        let text: String = text.replace("\r\n", "\n").replace('\r', "\n");
        let text: String = text.chars().take(room).collect();
        self.text.insert_str(self.at, &text);
        self.at += text.len();
    }

    fn before(&self) -> usize {
        let last = self.text[..self.at].graphemes(true).next_back();
        self.at - last.map_or(0, str::len)
    }

    fn after(&self) -> usize {
        let next = self.text[self.at..].graphemes(true).next();
        self.at + next.map_or(0, str::len)
    }

    /// The start of the word left of the cursor.
    fn word_start(&self) -> usize {
        let left = self.text[..self.at].trim_end();
        left.rfind(char::is_whitespace).map_or(0, |at| {
            at + left[at..].chars().next().map_or(0, char::len_utf8)
        })
    }

    /// The end of the word right of the cursor.
    fn word_end(&self) -> usize {
        let right = &self.text[self.at..];
        let word = right.trim_start();
        let gap = right.len() - word.len();
        let word = word.find(char::is_whitespace).unwrap_or(word.len());
        self.at + gap + word
    }

    fn line_start(&self) -> usize {
        self.text[..self.at].rfind('\n').map_or(0, |at| at + 1)
    }

    fn line_end(&self) -> usize {
        self.text[self.at..]
            .find('\n')
            .map_or(self.text.len(), |at| self.at + at)
    }

    fn remove(&mut self, from: usize, to: usize) {
        self.text.replace_range(from..to, "");
        self.at = from;
    }

    /// Moves, deletes or types.
    pub fn on_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            self.on_control(key.code);
            return;
        }
        if key.modifiers.contains(KeyModifiers::ALT) && self.on_alt(key.code) {
            return;
        }
        match key.code {
            KeyCode::Char(c) => self.insert(c.encode_utf8(&mut [0; 4])),
            KeyCode::Enter => self.insert("\n"),
            KeyCode::Backspace => self.remove(self.before(), self.at),
            KeyCode::Delete => self.remove(self.at, self.after()),
            KeyCode::Left => self.at = self.before(),
            KeyCode::Right => self.at = self.after(),
            KeyCode::Home => self.at = self.line_start(),
            KeyCode::End => self.at = self.line_end(),
            KeyCode::Up => self.step_row(|row| row.checked_sub(1)),
            KeyCode::Down => self.step_row(|row| Some(row + 1)),
            _ => {}
        }
    }

    /// Moves or deletes by words; false for a key that does not.
    fn on_alt(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('b') | KeyCode::Left => self.at = self.word_start(),
            KeyCode::Char('f') | KeyCode::Right => self.at = self.word_end(),
            KeyCode::Char('d') | KeyCode::Delete => self.remove(self.at, self.word_end()),
            KeyCode::Backspace => self.remove(self.word_start(), self.at),
            _ => return false,
        }
        true
    }

    fn on_control(&mut self, code: KeyCode) {
        match code {
            KeyCode::Char('a') => self.at = self.line_start(),
            KeyCode::Char('e') => self.at = self.line_end(),
            KeyCode::Char('u') => self.remove(self.line_start(), self.at),
            KeyCode::Char('k') => self.remove(self.at, self.line_end()),
            KeyCode::Char('h') => self.remove(self.before(), self.at),
            KeyCode::Char('d') => self.remove(self.at, self.after()),
            KeyCode::Left => self.at = self.word_start(),
            KeyCode::Right => self.at = self.word_end(),
            KeyCode::Char('w') | KeyCode::Backspace => self.remove(self.word_start(), self.at),
            _ => {}
        }
    }

    /// The text in rows of `width` cells: where each starts and ends.
    fn rows(&self, width: usize) -> Vec<(usize, usize)> {
        let mut rows = Vec::new();
        let (mut start, mut used) = (0, 0);
        for (at, sign) in self.text.grapheme_indices(true) {
            if sign == "\n" {
                rows.push((start, at));
                (start, used) = (at + 1, 0);
                continue;
            }
            let cells = sign_cells(sign);
            if used + cells > width.max(1) {
                rows.push((start, at));
                (start, used) = (at, 0);
            }
            used += cells;
        }
        rows.push((start, self.text.len()));
        rows
    }

    /// The row with the cursor.
    fn row(&self, rows: &[(usize, usize)]) -> usize {
        rows.iter()
            .rposition(|(start, _)| *start <= self.at)
            .unwrap_or(0)
    }

    fn step_row(&mut self, step: impl Fn(usize) -> Option<usize>) {
        let rows = self.rows(self.width);
        let row = self.row(&rows);
        let Some(&(start, end)) = step(row).and_then(|row| rows.get(row)) else {
            return;
        };
        let column = self.text[rows[row].0..self.at].chars().count();
        let to = self.text[start..end].char_indices().nth(column);
        self.at = to.map_or(end, |(at, _)| start + at);
    }

    /// The last rows up to the cursor, at most `height`, each of `width` cells.
    pub fn draw(&mut self, width: usize, height: usize, style: Style) -> Lines {
        self.width = width.saturating_sub(1).max(1); // room for the cursor at the end
        let rows = self.rows(self.width);
        let row = self.row(&rows);
        let first = (row + 1).saturating_sub(height);
        rows.iter()
            .enumerate()
            .skip(first)
            .take(height)
            .map(|(at, &(start, end))| {
                let cursor = (at == row).then_some(self.at);
                self.draw_row(start, end, cursor, style)
            })
            .collect()
    }

    fn draw_row(&self, start: usize, end: usize, at: Option<usize>, style: Style) -> Line<'static> {
        let shown = |from: usize, to: usize| {
            let text = &self.text[from..to];
            if self.is_secret {
                text.chars().map(|_| SECRET).collect()
            } else {
                text.to_owned()
            }
        };
        let Some(at) = at else {
            return style.paint(shown(start, end)).into();
        };
        let cursor = style.add_modifier(Modifier::REVERSED);
        let next = self.after().min(end);
        let under: Span = if at < end {
            cursor.paint(shown(at, next))
        } else {
            cursor.paint(" ")
        };
        vec![
            style.paint(shown(start, at)),
            under,
            style.paint(shown(next.max(at), end)),
        ]
        .into()
    }
}
