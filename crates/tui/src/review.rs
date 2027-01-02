//! The review screen: which batch, file and change is shown, and its keys.

use hansei_batch::{Column, Decision, FileStatus, Scope, SuggestionStatus};
use hansei_diff::Mode;
use hansei_service::{Api, BatchSummary, DecideResult, FileView, Layout, Secrets, Verdict};

use crate::model::{
    CONTEXT, Commands, External, Input, Model, Msg, Overlay, Screen, Target, act, down, load,
};

/// Lines that stay visible when a page is turned.
const PAGE_OVERLAP: usize = 4;
/// Lines above the header of the current change.
const HEAD_ROOM: usize = 3;
/// The first version with one before it.
const SECOND: usize = 2;

/// A direction in a list.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Back,
}

impl Model {
    /// The batches the review screen walks through.
    pub fn reviewable(&self) -> Vec<&BatchSummary> {
        let waits = |b: &&BatchSummary| {
            matches!(b.column, Column::Review | Column::Feedback) || b.id == self.batch_id
        };
        self.batches.iter().filter(waits).collect()
    }

    /// Shows another batch or file; what was loaded for the last one goes.
    pub fn go_to(&mut self, batch: String, path: String) {
        if batch != self.batch_id {
            self.batch = None;
        }
        (self.batch_id, self.path, self.file) = (batch, path, None);
    }

    /// Keeps the current batch or selects the first waiting one.
    pub fn pick_batch(&mut self) -> Commands {
        let list = self.reviewable();
        if list.iter().any(|b| b.id == self.batch_id) {
            return Vec::new();
        }
        let first = list.first().map(|b| b.id.clone()).unwrap_or_default();
        self.go_to(first, String::new());
        self.load_batch()
    }

    /// Keeps the current file or takes the one the batch opens with.
    pub fn pick_file(&mut self) -> Commands {
        let Some(view) = self.batch.as_ref().filter(|b| !b.batch.files.is_empty()) else {
            (self.path, self.file) = (String::new(), None);
            return Vec::new();
        };
        if !view.batch.files.iter().any(|f| f.path == self.path) {
            self.path.clone_from(&view.first);
        }
        self.load_file()
    }

    pub fn show_file(&mut self, view: FileView) {
        if view.batch != self.batch_id || view.path != self.path {
            return; // you moved on meanwhile
        }
        if view.revealed != (self.secrets == Secrets::Revealed) {
            return; // asked before the last "z"; the answer to that one shows the right text
        }
        let shown = self.file.as_ref();
        let is_same = shown.is_some_and(|f| f.path == view.path && f.batch == view.batch);
        if !is_same {
            (self.hunk, self.scroll) = (view.first, 0);
        }
        self.hunk = self.hunk.min(view.hunks.len().saturating_sub(1));
        self.file = Some(view);
        self.scroll_to_hunk();
    }

    pub fn after_decision(&mut self, result: DecideResult) -> Commands {
        if !result.message.is_empty() {
            self.show_toast(result.message.clone());
        }
        let mut commands = self.load_batch();
        commands.extend(Self::load_batches());
        commands.extend(Self::load_home());
        if result.written || result.skipped {
            // Move on to the next open file of the batch; it loads with the batch.
            if !result.next_file.is_empty() {
                self.path.clone_from(&result.next_file);
            }
        } else {
            self.hunk = result.next;
            commands.extend(self.load_file());
        }
        if result.done {
            self.done = Some(result);
        }
        commands
    }

    pub fn on_done_key(&mut self, key: &str) -> Commands {
        match key {
            "enter" => {
                self.done = None;
                let mut waiting = self.reviewable().into_iter();
                let next = waiting.find(|b| b.id != self.batch_id && b.column == Column::Review);
                let Some(next) = next.map(|b| b.id.clone()) else {
                    return self.show_start();
                };
                self.go_to(next, String::new());
                self.load_batch()
            }
            "u" => {
                self.done = None;
                let id = self.batch_id.clone();
                act(move |api| api.undo_batch(&id))
            }
            "esc" | "q" => {
                self.done = None;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    pub fn on_review_key(&mut self, key: &str) -> Commands {
        if self.batch.is_none() {
            return if key == "enter" {
                self.open_task()
            } else {
                Vec::new()
            };
        }
        if self.on_move_key(key) {
            return Vec::new();
        }
        match key {
            "J" => self.step_file(Step::Next),
            "K" => self.step_file(Step::Back),
            "]" => self.step_batch(Step::Next),
            "[" => self.step_batch(Step::Back),
            "a" => self.decide(Decision::Accepted),
            "p" => self.decide(Decision::Pending),
            "A" => self.decide_file(Decision::Accepted),
            "X" => self.decide_file(Decision::Rejected),
            "m" | "z" => self.toggle_view(key),
            _ => self.on_review_action(key),
        }
    }

    /// Switches between the layouts, or shows and hides secrets.
    fn toggle_view(&mut self, key: &str) -> Commands {
        if key == "m" {
            self.mode = match self.mode {
                Mode::Split => Mode::Unified,
                Mode::Unified => Mode::Split,
            };
        } else {
            self.secrets = match self.secrets {
                Secrets::Masked => Secrets::Revealed,
                Secrets::Revealed => Secrets::Masked,
            };
        }
        self.load_file()
    }

    /// Moves within the file or opens the line; true if the key did.
    fn on_move_key(&mut self, key: &str) -> bool {
        let page = self.body_height().saturating_sub(PAGE_OVERLAP).max(1);
        match key {
            "j" | "down" => {
                let count = self.file.as_ref().map_or(0, |f| f.hunks.len());
                self.hunk = down(self.hunk, count);
                self.scroll_to_hunk();
            }
            "k" | "up" => {
                self.hunk = self.hunk.saturating_sub(1);
                self.scroll_to_hunk();
            }
            "pgdown" | "ctrl+d" | " " => self.scroll = self.scroll.saturating_add(page),
            "pgup" | "ctrl+u" => self.scroll = self.scroll.saturating_sub(page),
            "g" | "home" => self.scroll = 0,
            "G" | "end" => self.scroll = usize::MAX, // cut when it is drawn
            "r" if self.current_hunk().is_some() => self.open_input(Input::Reason),
            "f" => {
                self.scope = if self.current_hunk().is_some() {
                    Scope::Hunk
                } else {
                    Scope::File
                };
                self.open_input(Input::Feedback);
            }
            "F" => {
                self.scope = Scope::Batch;
                self.open_input(Input::Feedback);
            }
            _ => return false,
        }
        true
    }

    fn on_review_action(&mut self, key: &str) -> Commands {
        let (batch, path) = self.place();
        match key {
            "e" if self.file.is_some() => {
                self.external = Some(External { batch, path });
                Vec::new()
            }
            "R" => {
                let hunk = self.current_hunk().map(|h| h.id.clone());
                let hunk = hunk.unwrap_or_default();
                act(move |api| api.regenerate(&batch, &path, &hunk))
            }
            "v" => self.cycle_version(),
            "V" => self.compare_versions(),
            "u" => {
                let status = self.file.as_ref().map(|f| f.status);
                if status != Some(FileStatus::Applied) {
                    return Vec::new();
                }
                act(move |api| api.undo_file(&batch, &path))
            }
            "y" => self.answer_suggestion(Verdict::Accept),
            "Y" => self.answer_suggestion(Verdict::Dismiss),
            "c" => act(move |api| api.cancel(&batch)),
            "i" => {
                let rule = self.current_hunk().map(|h| h.rule.clone());
                let Some(rule) = rule.filter(|rule| !rule.is_empty()) else {
                    return Vec::new();
                };
                load(move |api| api.rule_section(&rule), Msg::Rule)
            }
            "O" => act(move |api| api.reopen(&batch, &path)),
            _ => Vec::new(),
        }
    }

    fn decide(&self, decision: Decision) -> Commands {
        let Some(hunk) = self.current_hunk().map(|h| h.id.clone()) else {
            return Vec::new();
        };
        let (id, path) = self.place();
        load(
            move |api| api.decide(&id, &path, &hunk, decision, ""),
            |result| Msg::Decided(Box::new(result)),
        )
    }

    fn decide_file(&self, decision: Decision) -> Commands {
        if self.file.is_none() {
            return Vec::new();
        }
        let (id, path) = self.place();
        load(
            move |api| api.decide_file(&id, &path, decision),
            |result| Msg::Decided(Box::new(result)),
        )
    }

    /// The next file, after the last one the next batch.
    fn step_file(&mut self, step: Step) -> Commands {
        let Some(view) = &self.batch else {
            return Vec::new();
        };
        let files = &view.batch.files;
        if files.is_empty() {
            return Vec::new();
        }
        let at = files.iter().position(|f| f.path == self.path).unwrap_or(0);
        let to = match step {
            Step::Next => Some(at + 1),
            Step::Back => at.checked_sub(1),
        };
        let Some(path) = to.and_then(|to| Some(files.get(to)?.path.clone())) else {
            return self.step_batch(step);
        };
        self.go_to(self.batch_id.clone(), path);
        self.load_file()
    }

    fn step_batch(&mut self, step: Step) -> Commands {
        let list = self.reviewable();
        if list.is_empty() {
            return Vec::new();
        }
        let at = list.iter().position(|b| b.id == self.batch_id);
        let at = at.unwrap_or(0);
        let to = match step {
            Step::Next => at + 1,
            Step::Back => at + list.len() - 1,
        };
        let id = list[to % list.len()].id.clone();
        self.go_to(id, String::new());
        self.load_batch()
    }

    /// Shows the version before, after the first one the last.
    fn cycle_version(&self) -> Commands {
        let Some(file) = self.file.as_ref().filter(|f| f.versions.len() >= SECOND) else {
            return Vec::new();
        };
        let before = file.current.saturating_sub(1);
        let n = if before == 0 {
            file.versions.len()
        } else {
            before
        };
        let (id, path) = self.place();
        act(move |api| api.set_version(&id, &path, n))
    }

    fn compare_versions(&self) -> Commands {
        let Some(file) = self.file.as_ref().filter(|f| f.current >= SECOND) else {
            return Vec::new();
        };
        let (from, to) = (file.current - 1, file.current);
        let title = self.t("compare", &[&from, &to]);
        let (id, path) = self.place();
        let layout = Layout {
            mode: Mode::Split,
            context: CONTEXT,
        };
        load(
            move |api| api.compare(&id, &path, from, to, layout),
            |compare| Msg::Overlay(Overlay { title, compare }),
        )
    }

    fn answer_suggestion(&self, verdict: Verdict) -> Commands {
        let mut all = self.batch.iter().flat_map(|b| &b.suggestions);
        let Some(open) = all.find(|s| s.status == SuggestionStatus::Open) else {
            return Vec::new();
        };
        let (id, suggestion) = (self.batch_id.clone(), open.id.clone());
        act(move |api: &dyn Api| api.suggestion(&id, &suggestion, verdict))
    }

    /// Scrolls so that the header of the current change sits near the top.
    fn scroll_to_hunk(&mut self) {
        let Some(file) = &self.file else {
            return;
        };
        let drawn = self.draw_file(file, self.panes().center);
        if let Some(Some(at)) = drawn.heads.get(self.hunk) {
            self.scroll = at.saturating_sub(HEAD_ROOM);
        }
    }

    /// Selects what was clicked: a batch or file in the list, the header of a change.
    pub fn on_click(&mut self, x: usize, y: usize) -> Commands {
        let hit = self
            .hits
            .iter()
            .find(|hit| hit.y == y && (hit.x.0..hit.x.1).contains(&x));
        match hit.map(|hit| &hit.target) {
            Some(Target::Hunk(at)) => {
                self.hunk = *at;
                Vec::new()
            }
            Some(Target::File(path)) => {
                let path = path.clone();
                self.go_to(self.batch_id.clone(), path);
                self.load_file()
            }
            Some(Target::Batch(id)) if *id != self.batch_id => {
                let id = id.clone();
                self.go_to(id, String::new());
                self.load_batch()
            }
            _ => Vec::new(),
        }
    }

    /// Opens a batch on the review screen.
    pub fn open(&mut self, batch: String, path: String) -> Commands {
        self.screen = Screen::Review;
        self.go_to(batch, path);
        let mut commands = Self::load_batches();
        commands.extend(self.load_batch());
        commands
    }
}
