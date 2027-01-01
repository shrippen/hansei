//! The thread with the AI, right of the diff.

use std::collections::BTreeMap;

use hansei_batch::{Author, Message, SuggestionStatus};
use hansei_service::BatchView;

use crate::input::SCOPES;
use crate::layout::{Lines, center, wrap, wrapped};
use crate::model::{Input, Model};
use crate::review_view::base_name;
use crate::theme::Paint;

const NAME: usize = 3;
const TEXT_GAP: usize = 4;

impl Model {
    pub fn view_thread(&self, width: usize, height: usize) -> Lines {
        let st = &self.st;
        let mut scopes = Vec::new();
        for (at, (scope, key)) in SCOPES.iter().enumerate() {
            if at > 0 {
                scopes.push(st.dim.paint(" ▸ "));
            }
            let label = self.t(key, &[]);
            let is_chosen = self.input == Some(Input::Feedback) && *scope == self.scope;
            scopes.push(if is_chosen {
                st.bar.paint(format!(" {label} "))
            } else {
                st.dim.paint(label)
            });
        }
        let mut lines = vec![st.dim.paint(self.caps("feedback")).into(), scopes.into()];
        let Some(batch) = &self.batch else {
            return lines;
        };

        // The latest messages stay visible.
        let hint = self.reason_hint(width);
        let room = height.saturating_sub(lines.len() + hint.len());
        let mut body = self.thread_lines(batch, width);
        body.drain(..body.len().saturating_sub(room));
        lines.extend(body);
        lines.resize(height.saturating_sub(hint.len()), "".into());
        lines.extend(hint.into_iter().map(|line| st.dim.paint(line).into()));
        lines
    }

    fn thread_lines(&self, batch: &BatchView, width: usize) -> Lines {
        let st = &self.st;
        let mut body = Lines::new();
        for message in &batch.thread {
            body.extend(if message.role == Author::System {
                self.round_lines(message, width)
            } else {
                self.message_lines(message, width)
            });
        }
        if let Some(text) = self.ai_text.get(&self.batch_id).filter(|t| !t.is_empty()) {
            body.push(st.key.paint(self.t("aiWriting", &[])).into());
            for line in wrap(text, width.saturating_sub(TEXT_GAP)) {
                body.push(st.dim.paint(format!("{:NAME$}{line}", "")).into());
            }
        }
        for suggestion in &batch.suggestions {
            if suggestion.status == SuggestionStatus::Open {
                let text = self.t("suggestion", &[&suggestion.text]);
                body.extend(wrapped(&text, width.saturating_sub(2), st.warn));
            }
        }
        body
    }

    fn message_lines(&self, message: &Message, width: usize) -> Lines {
        let st = &self.st;
        let (who, style) = if message.role == Author::User {
            (self.t("you", &[]), st.info)
        } else {
            (self.t("ai", &[]), st.key)
        };
        let label = self.reason_label(&message.quick);
        let text = if label.is_empty() {
            message.text.clone()
        } else {
            format!("[{label}] {}", message.text)
        };
        let is_open = message.question && !message.answered;
        let tone = if is_open { st.warn } else { st.base };

        let mut name = who;
        let mut out = Lines::new();
        for line in wrap(&text, width.saturating_sub(TEXT_GAP)) {
            let start = style.paint(format!("{name:NAME$}"));
            out.push(vec![start, tone.paint(line)].into());
            name.clear();
        }
        out
    }

    /// The end of a round: which files got which version.
    fn round_lines(&self, message: &Message, width: usize) -> Lines {
        let text = if message.versions.is_empty() {
            message.text.clone()
        } else {
            versions(&message.versions)
        };
        let lines = wrapped(&format!("── {text} ──"), width, self.st.dim);
        lines.into_iter().map(|line| center(line, width)).collect()
    }
}

fn versions(files: &BTreeMap<String, usize>) -> String {
    let one = |(path, n): (&String, &usize)| format!("{} → v{n}", base_name(path));
    files.iter().map(one).collect::<Vec<_>>().join(" · ")
}
