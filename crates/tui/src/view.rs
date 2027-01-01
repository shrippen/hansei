//! Puts a frame together: header, the screen, two lines at the bottom.

use std::time::Instant;

use hansei_service::Secrets;
use ratatui::style::Modifier;
use ratatui::text::Line;

use crate::layout::{Lines, cells, column, columns, fill, fit, joined, line_cells, trunc};
use crate::model::{Input, Model, Screen};
use crate::review_view::{cost_text, thousands};
use crate::theme::Paint;

pub const HEADER: usize = 1;
const FOOTER: usize = 2;
const MIN_BODY: usize = 3;
/// Cells the provider needs at least, else it is left out.
const MIN_PROVIDER: usize = 8;
const KEY: usize = 9;

const TABS: [(Screen, &str); 5] = [
    (Screen::Review, "tab.review"),
    (Screen::Board, "tab.board"),
    (Screen::Start, "tab.start"),
    (Screen::Journal, "tab.journal"),
    (Screen::Settings, "tab.settings"),
];

/// The groups of the help: title and keys.
const HELP: [(&str, &str); 9] = [
    ("help.review", "keys.review"),
    ("help.board", "keys.board"),
    ("help.start", "keys.start"),
    ("help.journal", "keys.journal"),
    ("help.settings", "keys.settings"),
    ("help.task", "keys.task"),
    ("help.input", "keys.input"),
    ("help.reason", "keys.reason"),
    ("help.global", "keys.global"),
];

impl Model {
    /// The whole screen; it fills `width` × `height` cells.
    pub fn view(&mut self) -> Lines {
        if self.width == 0 {
            return Lines::new();
        }
        self.hits.clear();
        let body = self.view_body();
        let mut lines = vec![self.view_header()];
        lines.extend(fit(body, self.width, self.body_height()));
        lines.extend(self.view_footer());
        lines
    }

    fn view_body(&mut self) -> Lines {
        if self.is_help {
            return self.view_help();
        }
        if let Some(overlay) = &self.overlay {
            return self.view_overlay(overlay);
        }
        if let Some(done) = &self.done {
            return self.view_done(done);
        }
        match self.screen {
            Screen::Start => self.view_start(),
            Screen::Review => self.view_review(),
            Screen::Board => self.view_board(),
            Screen::Journal => self.view_journal(),
            Screen::Settings => self.view_settings(),
            Screen::Task => self.view_task(),
        }
    }

    pub fn body_height(&self) -> usize {
        self.height.saturating_sub(HEADER + FOOTER).max(MIN_BODY)
    }

    fn view_header(&self) -> Line<'static> {
        let st = &self.st;
        let mut line = Line::from(vec![st.bar.paint(" HANSEI "), " ".into()]);
        for (screen, key) in TABS {
            let is_shown =
                self.screen == screen || (self.screen == Screen::Task && self.back == screen);
            let style = if is_shown {
                st.strong.add_modifier(Modifier::UNDERLINED)
            } else {
                st.dim
            };
            line.spans
                .push(style.paint(format!(" {} ", self.t(key, &[]))));
        }
        let room = self.width.saturating_sub(line_cells(&line) + 2);
        if room >= MIN_PROVIDER {
            let right = trunc(&self.provider_text(), room);
            let right = st.dim.paint(right);
            let gap = self.width - line_cells(&line) - cells(&right.content) - 1;
            line.spans.extend([" ".repeat(gap).into(), right]);
        }
        fill(line, self.width)
    }

    /// The default provider, on the review screen with what the batch used.
    fn provider_text(&self) -> String {
        let Some(status) = &self.status else {
            return String::new();
        };
        let demo = if status.demo { "DEMO" } else { "" };
        let Some(provider) = status.providers.iter().find(|p| p.is_default) else {
            return demo.to_owned();
        };
        let (mut tokens, mut cost) = (String::new(), String::new());
        let batch = self
            .batch
            .as_ref()
            .filter(|_| self.screen == Screen::Review);
        if let Some(batch) = batch {
            let usage = self.usage_of(&batch.batch);
            if usage.input + usage.output > 0 {
                tokens = self.t("cost", &[&thousands(usage)]);
                cost = joined(&[cost_text(usage), provider.currency.clone()], " ");
            }
            if usage.cost <= 0.0 {
                cost.clear();
            }
        }
        let parts = [demo, &provider.name, &provider.model, &tokens, &cost];
        joined(&parts, " · ")
    }

    fn view_footer(&mut self) -> Lines {
        let top = match self.input {
            Some(input) => self.view_input(input),
            None => self.view_notice(),
        };
        let keys = match self.input {
            Some(Input::Reason) => "keys.reason",
            Some(_) => "keys.input",
            None => self.screen_keys(),
        };
        let keys = trunc(&self.t(keys, &[]), self.width);
        vec![
            fill(top, self.width),
            fill(self.st.dim.paint(keys).into(), self.width),
        ]
    }

    /// The most important thing to say: an error, a note, visible secrets, a newer release.
    fn view_notice(&self) -> Line<'static> {
        let st = &self.st;
        let cut = |text: String| trunc(&text, self.width);
        if !self.error.is_empty() {
            return st.fail.paint(cut(format!("✗ {}", self.error))).into();
        }
        let toast = self.toast.as_ref();
        if let Some((text, _)) = toast.filter(|(_, until)| Instant::now() < *until) {
            return st.ok.paint(cut(format!("✓ {text}"))).into();
        }
        if self.secrets == Secrets::Revealed {
            let text = format!("⚠ {}", self.t("revealOn", &[]));
            return st.warn.paint(cut(text)).into();
        }
        let update = self.home.as_ref().and_then(|home| home.update.as_ref());
        match update.filter(|_| self.screen == Screen::Start) {
            Some(new) => {
                let text = self.t("updateHint", &[&new.version, &new.url]);
                st.key.paint(cut(text)).into()
            }
            None => Line::default(),
        }
    }

    fn screen_keys(&self) -> &'static str {
        match self.screen {
            Screen::Review => "keys.review",
            Screen::Board => "keys.board",
            Screen::Start => "keys.start",
            Screen::Journal => "keys.journal",
            Screen::Settings => "keys.settings",
            Screen::Task => "keys.task",
        }
    }

    /// The keys of the current screen first, then the rest.
    fn view_help(&self) -> Lines {
        let st = &self.st;
        let title = st.strong.paint(self.t("help", &[]));
        let mut lines: Lines = vec![vec![title, st.dim.paint("  (Esc)")].into(), "".into()];
        let mut groups = HELP;
        groups.sort_by_key(|(_, keys)| *keys != self.screen_keys());
        for (title, keys) in groups {
            lines.push(st.key.paint(self.caps(title)).into());
            for part in self.t(keys, &[]).split(" · ") {
                let (key, what) = part.split_once(' ').unwrap_or((part, ""));
                let key = st.strong.paint(format!("  {} ", column(key, KEY)));
                lines.push(vec![key, st.base.paint(what)].into());
            }
            lines.push("".into());
        }
        columns(lines, self.width, self.body_height())
    }
}
