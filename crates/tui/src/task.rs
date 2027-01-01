//! The screen for a new task: text, folders, provider, estimate.

use std::thread;
use std::time::Duration;

use hansei_service::{Api, Estimate, TaskInput};
use ratatui::crossterm::event::KeyEvent;
use ratatui::text::Line;

use crate::layout::Lines;
use crate::model::{Commands, Model, Msg, Screen, TaskPart, down, load};
use crate::review_view::base_name;
use crate::theme::Paint;

const TEMPLATES: [&str; 3] = ["template1", "template2", "template3"];
/// The estimate waits until you stop typing.
const TYPING_PAUSE: Duration = Duration::from_millis(400);
const TEXT_LINES: usize = 4;

impl Model {
    pub fn open_task(&mut self) -> Commands {
        (self.back, self.screen) = (self.screen, Screen::Task);
        self.task_part = TaskPart::Text;
        (self.estimate, self.find_only) = (None, false);
        self.picked.clear();
        self.scope_row = 0;
        self.task.set(&std::mem::take(&mut self.draft));
        let providers = self.status.iter().flat_map(|s| &s.providers);
        let default = providers.clone().position(|p| p.is_default);
        self.task_provider = default.unwrap_or(0);
        Vec::new()
    }

    fn scopes(&self) -> &[String] {
        self.status.as_ref().map_or(&[], |status| &status.scopes)
    }

    fn task_input(&self) -> TaskInput {
        let picked = self.scopes().iter().filter(|f| self.picked.contains(*f));
        let mut providers = self.status.iter().flat_map(|s| &s.providers);
        let provider = providers.nth(self.task_provider);
        TaskInput {
            instruction: self.task.text().to_owned(),
            scope: picked.cloned().collect(),
            provider: provider.map(|p| p.name.clone()).unwrap_or_default(),
            find_only: self.find_only,
        }
    }

    pub fn on_task_key(&mut self, key: KeyEvent, name: &str) -> Commands {
        match name {
            "esc" => {
                self.screen = self.back;
                return Vec::new();
            }
            "tab" => {
                self.task_part = match self.task_part {
                    TaskPart::Text => TaskPart::Folders,
                    TaskPart::Folders => TaskPart::Text,
                };
            }
            "ctrl+f" => {
                self.find_only = !self.find_only;
                return Vec::new();
            }
            "ctrl+t" => self.next_template(),
            "ctrl+p" => {
                let count = self.status.as_ref().map_or(0, |s| s.providers.len());
                self.task_provider = (self.task_provider + 1) % count.max(1);
            }
            "ctrl+s" => return self.submit_task(),
            _ if self.task_part == TaskPart::Folders => return self.on_folder_list_key(name),
            _ => {
                self.task.on_key(key);
                return self.estimate_later();
            }
        }
        self.load_estimate()
    }

    fn submit_task(&mut self) -> Commands {
        let input = self.task_input();
        if input.instruction.trim().is_empty() {
            return Vec::new();
        }
        self.screen = Screen::Board;
        vec![Box::new(move |api| {
            let text = input.instruction.clone();
            if let Err(error) = api.task(input) {
                let error = error.to_string();
                return Msg::Refused { error, text };
            }
            match api.batches() {
                Ok(batches) => Msg::Batches(batches),
                Err(error) => Msg::Failed(error.to_string()),
            }
        })]
    }

    /// Moves in the folder list or picks; a folder covers its sub folders.
    fn on_folder_list_key(&mut self, key: &str) -> Commands {
        match key {
            "j" | "down" => self.scope_row = down(self.scope_row, self.scopes().len()),
            "k" | "up" => self.scope_row = self.scope_row.saturating_sub(1),
            " " => {
                let Some(folder) = self.scopes().get(self.scope_row).cloned() else {
                    return Vec::new();
                };
                if self.picked.remove(&folder) {
                    return self.load_estimate();
                }
                if !self.is_covered(&folder) {
                    let inside = format!("{folder}/");
                    self.picked.retain(|other| !other.starts_with(&inside));
                    self.picked.insert(folder);
                }
                return self.load_estimate();
            }
            _ => {}
        }
        Vec::new()
    }

    /// The folder or one of its parents is picked.
    fn is_covered(&self, folder: &str) -> bool {
        self.picked.iter().any(|picked| {
            let rest = folder.strip_prefix(picked.as_str());
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    }

    /// Goes through the templates; your own text stays.
    fn next_template(&mut self) {
        let text = self.task.text();
        let at = TEMPLATES.iter().position(|key| self.t(key, &[]) == text);
        let next = match at {
            Some(at) => (at + 1) % TEMPLATES.len(),
            None if text.is_empty() => 0,
            None => return,
        };
        self.task.set(&self.t(TEMPLATES[next], &[]));
    }

    pub fn load_estimate(&self) -> Commands {
        let input = self.task_input();
        load(move |api: &dyn Api| api.estimate(&input), Msg::Estimate)
    }

    /// Estimates once no further key came for a moment.
    pub fn estimate_later(&mut self) -> Commands {
        self.typed += 1;
        let typed = self.typed;
        vec![Box::new(move |_| {
            thread::sleep(TYPING_PAUSE);
            Msg::Typed(typed)
        })]
    }

    pub fn view_task(&mut self) -> Lines {
        let st = self.st;
        let mut lines: Lines = vec![st.strong.paint(self.t("newTask", &[])).into(), "".into()];
        let is_typing = self.task_part == TaskPart::Text;
        let bar = if is_typing { st.key } else { st.border };
        let mut text = self
            .task
            .draw(self.width.saturating_sub(2), TEXT_LINES, st.base);
        if self.task.text().is_empty() {
            text = vec![st.dim.paint(self.t("taskHint", &[])).into()];
        }
        text.resize(TEXT_LINES, "".into());
        for mut line in text {
            line.spans.insert(0, bar.paint("┃ "));
            lines.push(line);
        }

        let scope = format!("{}  {}", self.caps("scope"), self.t("scopeAll", &[]));
        lines.extend(["".into(), st.dim.paint(scope).into()]);
        let folders = self.folder_lines();
        let options = self.option_lines();
        // The folder you are at stays in view, the options too.
        let room = self
            .body_height()
            .saturating_sub(lines.len() + options.len());
        let first = (self.scope_row + 1).saturating_sub(room.max(1));
        lines.extend(folders.into_iter().skip(first).take(room));
        lines.extend(options);
        lines
    }

    /// The folders as a list with boxes, sub folders indented.
    fn folder_lines(&self) -> Lines {
        let st = &self.st;
        let is_active = self.task_part == TaskPart::Folders;
        let line = |(at, folder): (usize, &String)| -> Line<'static> {
            let tick = if self.picked.contains(folder) {
                st.key.paint("[x]")
            } else if self.is_covered(folder) {
                st.dim.paint("[x]")
            } else {
                st.base.paint("[ ]")
            };
            let is_here = is_active && at == self.scope_row;
            let indent = "  ".repeat(folder.matches('/').count());
            let name = format!(" {indent}{}", base_name(folder));
            let mark = if is_here { "▌" } else { " " };
            vec![st.key.paint(mark), tick, st.base.paint(name)].into()
        };
        self.scopes().iter().enumerate().map(line).collect()
    }

    fn option_lines(&self) -> Lines {
        let st = &self.st;
        let mut providers = self.status.iter().flat_map(|s| &s.providers);
        let provider = providers.nth(self.task_provider);
        let provider = provider.map(|p| format!("{} · {}", p.name, p.model));
        let (find, action) = if self.find_only {
            ("●", "findNotes")
        } else {
            ("○", "createBatch")
        };
        let option = |key: &str, value: String, hint: String| -> Line<'static> {
            let name = st.dim.paint(format!("{}  ", self.caps(key)));
            vec![name, st.strong.paint(value), st.dim.paint(hint)].into()
        };
        let hint = format!("  (Ctrl+F) · {} (Ctrl+T)", self.t("templates", &[]));
        let mut lines = vec![
            "".into(),
            option(
                "provider",
                provider.unwrap_or_default(),
                "  (Ctrl+P)".into(),
            ),
            option("findOnly", find.into(), hint),
        ];
        if let Some(estimate) = &self.estimate {
            lines.extend(["".into(), self.estimate_line(estimate)]);
        }
        let action = st.strong.paint(self.t(action, &[]));
        lines.extend(["".into(), vec![st.key.paint("Ctrl+S "), action].into()]);
        lines
    }

    fn estimate_line(&self, estimate: &Estimate) -> Line<'static> {
        let tokens = (estimate.tokens + 500) / 1000;
        let mut line = vec![self.st.muted.paint(self.t("estimate", &[&tokens]))];
        if estimate.has_price {
            let cost = format!("{:.2}", estimate.cost);
            let cost = self.t("estimateCost", &[&cost, &estimate.currency]);
            line.push(self.st.muted.paint(format!(" · {cost}")));
        }
        if !estimate.blocked.is_empty() {
            let blocked = self.t("localBlocked", &[&estimate.blocked.len()]);
            line.push(self.st.warn.paint(format!(" · {blocked}")));
        }
        line.into()
    }
}
