//! The journal: every write to the vault, with its diff and undo.

use hansei_service::JournalView;
use ratatui::text::Line;

use crate::board::stamp;
use crate::layout::{Lines, column, trunc};
use crate::model::{Commands, Model, Msg, Overlay, down, load};
use crate::theme::Paint;

const PATH: usize = 48;

impl Model {
    pub fn on_journal_key(&mut self, key: &str) -> Commands {
        match key {
            "j" | "down" => self.journal_row = down(self.journal_row, self.journal.len()),
            "k" | "up" => self.journal_row = self.journal_row.saturating_sub(1),
            _ => {
                let entry = self.journal.get(self.journal_row).cloned();
                return entry.map_or_else(Vec::new, |entry| self.on_entry_key(key, entry));
            }
        }
        Vec::new()
    }

    fn on_entry_key(&mut self, key: &str, entry: JournalView) -> Commands {
        match key {
            "u" if entry.covered => {
                self.show_toast(self.t("undoLater", &[]));
                Vec::new()
            }
            "u" => load(
                move |api| api.undo_file(&entry.batch, &entry.path),
                |_| Msg::JournalChanged,
            ),
            "U" => load(
                move |api| api.undo_batch(&entry.batch),
                |_| Msg::JournalChanged,
            ),
            // What this write changed, before you undo it.
            "enter" | "d" => {
                let title = format!("{} · {}  (Esc)", entry.path, stamp(entry.time));
                load(
                    move |api| api.journal_diff(&entry.id),
                    |compare| Msg::Overlay(Overlay { title, compare }),
                )
            }
            "b" => self.open(entry.batch, entry.path),
            _ => Vec::new(),
        }
    }

    pub fn view_journal(&self) -> Lines {
        if self.journal.is_empty() {
            return vec![self.st.dim.paint(self.t("journalEmpty", &[])).into()];
        }
        let mut lines = Lines::new();
        let mut selected = 0;
        let mut last_batch = "";
        for (at, entry) in self.journal.iter().enumerate() {
            if entry.batch != last_batch {
                last_batch = &entry.batch;
                let title = trunc(&entry.title, self.width);
                lines.push(self.st.dim.paint(title).into());
            }
            if at == self.journal_row {
                selected = lines.len();
            }
            lines.push(self.entry_line(entry, at == self.journal_row));
        }

        // The selected entry stays in view.
        let room = self.body_height().saturating_sub(1).max(1);
        let first = (selected + 1).saturating_sub(room);
        let title = self.st.dim.paint(self.caps("tab.journal"));
        let mut out = vec![title.into()];
        out.extend(lines.into_iter().skip(first).take(room));
        out
    }

    fn entry_line(&self, entry: &JournalView, is_selected: bool) -> Line<'static> {
        let st = &self.st;
        let mark = if is_selected { "▌ " } else { "  " };
        let place = format!("{}  {} ", stamp(entry.time), column(&entry.path, PATH));
        let mut line = vec![
            st.key.paint(mark),
            st.base.paint(place),
            st.add.paint(format!("+{} ", entry.added)),
            st.del.paint(format!("-{}", entry.removed)),
        ];
        if entry.undone {
            line.push(st.dim.paint(format!(" {}", self.t("undoneMark", &[]))));
        }
        if entry.new {
            line.push(st.info.paint(format!(" {}", self.t("newMark", &[]))));
        }
        line.into()
    }
}
