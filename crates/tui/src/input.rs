//! The line at the bottom: feedback, reasons, keys and values of the settings.

use hansei_batch::{Decision, Scope};
use hansei_service::{FeedbackInput, ReasonView};
use ratatui::crossterm::event::KeyEvent;
use ratatui::text::Line;
use unicode_width::UnicodeWidthStr;

use crate::model::{Commands, Input, Model, Msg, load};
use crate::theme::Paint;

const PROMPT: &str = "› ";
const MIN_LINE: usize = 10;
const REASON_GAP: &str = " · ";

/// The scopes of feedback from narrow to wide, with the names of their texts.
pub const SCOPES: [(Scope, &str); 3] = [
    (Scope::Hunk, "scope.hunk"),
    (Scope::File, "scope.file"),
    (Scope::Batch, "scope.batch"),
];

impl Model {
    pub fn open_input(&mut self, input: Input) {
        self.input = Some(input);
        self.quick.clear();
        (self.remember, self.again) = (false, false);
        self.line.set("");
        self.line.is_secret = input == Input::Key;
    }

    pub fn on_input_key(&mut self, key: KeyEvent, name: &str) -> Commands {
        match name {
            "esc" => self.input = None,
            "tab" => match self.input {
                Some(Input::Feedback) => {
                    self.scope = match self.scope {
                        Scope::Hunk => Scope::File,
                        Scope::File => Scope::Batch,
                        Scope::Batch => Scope::Hunk,
                    };
                }
                Some(Input::Reason) => self.again = !self.again,
                _ => {}
            },
            "ctrl+r" => self.remember = !self.remember,
            "enter" => return self.submit_input(),
            _ if self.line.text().is_empty() && self.pick_reason(name) => {}
            _ => self.line.on_key(key),
        }
        Vec::new()
    }

    fn submit_input(&mut self) -> Commands {
        let text = self.line.text().trim().to_owned();
        match self.input.take() {
            Some(Input::Reason) => self.submit_reason(text),
            Some(Input::Feedback) => self.submit_feedback(text),
            Some(Input::Setting) => self.submit_setting(&text),
            Some(Input::Key) => {
                self.line.set(""); // the key does not stay in memory
                let provider = self.key_for.clone();
                let toast = format!("{provider} ✓");
                load(
                    move |api| api.set_key(&provider, &text),
                    |()| Msg::Toast(toast),
                )
            }
            None => Vec::new(),
        }
    }

    /// Rejects the current change, with a new proposal if asked for.
    fn submit_reason(&mut self, text: String) -> Commands {
        let Some(hunk) = self.current_hunk().map(|hunk| hunk.id.clone()) else {
            return Vec::new();
        };
        let (id, path) = self.place();
        let (quick, again) = (self.quick.clone(), self.again);
        let reason = if text.is_empty() {
            self.reason_label(&quick)
        } else {
            text
        };
        let wish = if reason.is_empty() {
            self.t("regen", &[])
        } else {
            reason.clone()
        };
        load(
            move |api| {
                let result = api.decide(&id, &path, &hunk, Decision::Rejected, &reason)?;
                if again {
                    api.feedback(FeedbackInput {
                        batch: id,
                        scope: Scope::Hunk,
                        path,
                        hunk,
                        text: wish,
                        quick,
                        remember: false,
                    })?;
                }
                Ok(result)
            },
            |result| Msg::Decided(Box::new(result)),
        )
    }

    fn submit_feedback(&mut self, text: String) -> Commands {
        if text.is_empty() && self.quick.is_empty() {
            return Vec::new();
        }
        let (batch, path) = self.place();
        let hunk = self.current_hunk().filter(|_| self.scope == Scope::Hunk);
        let input = FeedbackInput {
            batch,
            scope: self.scope,
            path: if self.scope == Scope::Batch {
                String::new()
            } else {
                path
            },
            hunk: hunk.map(|hunk| hunk.id.clone()).unwrap_or_default(),
            text: text.clone(),
            quick: self.quick.clone(),
            remember: self.remember,
        };
        vec![Box::new(move |api| match api.feedback(input) {
            Ok(_) => Msg::Nothing,
            Err(error) => Msg::Refused {
                error: error.to_string(),
                text,
            },
        })]
    }

    pub fn view_input(&mut self, input: Input) -> Line<'static> {
        let st = self.st;
        let mut spans = match input {
            Input::Feedback => {
                let scope = SCOPES.iter().find(|(scope, _)| *scope == self.scope);
                let target = self.t(scope.map_or("", |(_, key)| key), &[]);
                vec![st.info.paint(self.t("prompt.fb", &[&target]))]
            }
            Input::Reason => vec![st.fail.paint(self.t("prompt.reason", &[]))],
            Input::Key => vec![st.warn.paint(self.t("prompt.key", &[&self.key_for]))],
            Input::Setting => vec![st.info.paint(self.setting_prompt())],
        };
        if input == Input::Feedback && self.remember {
            spans.push(st.warn.paint(format!(" · {}", self.t("remember", &[]))));
        }
        if input == Input::Reason && self.again {
            spans.push(st.info.paint(format!(" · {}", self.t("regen", &[]))));
        }
        if !self.quick.is_empty() {
            let label = self.reason_label(&self.quick);
            spans.push(st.key.paint(format!(" [{label}]")));
        }
        spans.push(st.base.paint(format!(" {PROMPT}")));

        let used: usize = spans.iter().map(ratatui::text::Span::width).sum();
        let room = self.width.saturating_sub(used).max(MIN_LINE);
        let typed = self.line.draw(room, 1, st.base);
        spans.extend(typed.into_iter().flat_map(|line| line.spans));
        spans.into()
    }

    /// The quick reasons the open line offers; the digit 1 picks the first. With no line open
    /// these are the ones for feedback.
    fn reasons(&self) -> Vec<&ReasonView> {
        let is_reject = self.input == Some(Input::Reason);
        let offered = |r: &&ReasonView| if is_reject { r.reject } else { r.feedback };
        let all = self.status.iter().flat_map(|status| &status.reasons);
        all.filter(offered).collect()
    }

    /// Selects the reason of a digit, or clears it when chosen again.
    fn pick_reason(&mut self, key: &str) -> bool {
        if !matches!(self.input, Some(Input::Reason | Input::Feedback)) {
            return false;
        }
        let at = key.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
        let Some(code) = at.and_then(|at| Some(self.reasons().get(at)?.code.clone())) else {
            return false;
        };
        self.quick = if self.quick == code {
            String::new()
        } else {
            code
        };
        true
    }

    /// The name of a reason, empty for a code the core does not know (any more).
    pub fn reason_label(&self, code: &str) -> String {
        let mut all = self.status.iter().flat_map(|status| &status.reasons);
        all.find(|reason| reason.code == code)
            .map(|reason| reason.label.clone())
            .unwrap_or_default()
    }

    /// Names the digits, e.g. "1 Fakt falsch · 2 Zu ausführlich". Lines break only between
    /// reasons, so a digit stays with its name.
    pub fn reason_hint(&self, width: usize) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for (at, reason) in self.reasons().into_iter().enumerate() {
            let part = format!("{} {}", at + 1, reason.label);
            match lines.last_mut() {
                Some(line) if line.width() + REASON_GAP.width() + part.width() <= width => {
                    line.push_str(REASON_GAP);
                    line.push_str(&part);
                }
                _ => lines.push(part),
            }
        }
        lines
    }
}
