//! Routes messages and keys.

use hansei_batch::Usage;
use hansei_service::{Event, EventKind};
use ratatui::crossterm::event::{KeyEvent, MouseButton, MouseEventKind};

use crate::keys;
use crate::model::{Commands, Model, Msg, Screen};
use crate::theme::Styles;

/// Characters of the AI's answer that stay visible while it writes.
const AI_TEXT_MAX: usize = 400;
const WHEEL: usize = 3;

impl Model {
    pub fn update(&mut self, message: Msg) -> Commands {
        match message {
            Msg::Nothing => {}
            Msg::Key(key) => return self.on_key(key),
            Msg::Mouse(mouse) => {
                let (x, y) = (usize::from(mouse.column), usize::from(mouse.row));
                return self.on_mouse(mouse.kind, x, y);
            }
            Msg::Paste(text) => return self.on_paste(&text),
            Msg::Size(width, height) => {
                (self.width, self.height) = (width.into(), height.into());
            }
            Msg::Event(event) => return self.on_event(event),
            Msg::Typed(count) if count == self.typed => return self.load_estimate(),
            Msg::Typed(_) => {}
            Msg::Failed(error) => self.fail(error),
            Msg::Refused { error, text } => {
                // An earlier one may still wait.
                self.draft = format!("{}\n\n{text}", self.draft).trim().to_owned();
                self.fail(error);
            }
            Msg::Toast(text) => self.show_toast(text),
            Msg::Open { batch, path } => return self.open(batch, path),
            Msg::JournalChanged => return Self::load_journal(),
            answer => return self.on_answer(answer),
        }
        Vec::new()
    }

    /// Takes what a background load brought.
    fn on_answer(&mut self, answer: Msg) -> Commands {
        match answer {
            Msg::Status(view) => {
                if view.style != self.style {
                    self.style = view.style;
                    self.st = Styles::new(view.style);
                }
                self.status = Some(*view);
            }
            Msg::Home(view) => self.home = Some(*view),
            Msg::Batches(batches) => {
                self.batches = batches;
                return self.pick_batch();
            }
            Msg::Batch(view) => {
                if view.batch.id == self.batch_id {
                    self.batch = Some(*view);
                    return self.pick_file();
                }
            }
            Msg::File(view) => self.show_file(*view),
            Msg::Journal(entries) => {
                self.journal_row = self.journal_row.min(entries.len().saturating_sub(1));
                self.journal = entries;
            }
            Msg::Settings(view) => self.settings = Some(*view),
            Msg::Estimate(estimate) => self.estimate = Some(estimate),
            Msg::Overlay(overlay) => self.overlay = Some(overlay),
            Msg::Findings(view) => self.findings = Some(*view),
            Msg::Rule(rule) => self.rule = Some(rule),
            Msg::Decided(result) => return self.after_decision(*result),
            _ => {}
        }
        Vec::new()
    }

    fn fail(&mut self, error: String) {
        self.error = error;
        self.toast = None;
    }

    /// Refreshes what an event touches.
    fn on_event(&mut self, event: Event) -> Commands {
        match event.kind {
            EventKind::Progress => {
                self.progress.insert(event.batch, event.text);
            }
            EventKind::Ai => {
                let text = self.ai_text.entry(event.batch).or_default();
                text.push_str(&event.text);
                let surplus = text.chars().count().saturating_sub(AI_TEXT_MAX);
                if let Some((start, _)) = text.char_indices().nth(surplus) {
                    text.drain(..start);
                }
            }
            EventKind::Toast => self.show_toast(event.text),
            EventKind::Error => self.error = event.text,
            EventKind::Usage => {
                if let Ok(usage) = serde_json::from_str::<Usage>(&event.text) {
                    self.live.insert(event.batch, usage);
                }
            }
            EventKind::Settings => {
                let mut commands = Self::load_status();
                commands.extend(Self::load_settings());
                commands.extend(Self::load_home());
                return commands;
            }
            EventKind::Vault => {
                let mut commands = Self::load_home();
                if self.findings.is_some() {
                    commands.extend(Self::load_findings());
                }
                return commands;
            }
            EventKind::Batch => return self.on_batch_event(&event.batch),
        }
        Vec::new()
    }

    fn on_batch_event(&mut self, id: &str) -> Commands {
        self.progress.remove(id);
        self.live.remove(id);
        let mut commands = Self::load_batches();
        commands.extend(Self::load_home());
        if id == self.batch_id {
            self.ai_text.remove(id);
            commands.extend(self.load_batch());
        }
        if self.screen == Screen::Journal {
            commands.extend(Self::load_journal());
        }
        commands
    }

    fn on_paste(&mut self, text: &str) -> Commands {
        if self.input.is_some() {
            self.line.insert(&text.replace(['\r', '\n'], " "));
            return Vec::new();
        }
        if self.screen != Screen::Task {
            return Vec::new();
        }
        self.task.insert(text);
        self.estimate_later()
    }

    /// Global keys first, then the open line, then the screen.
    fn on_key(&mut self, key: KeyEvent) -> Commands {
        let name = keys::name(key);
        if name == "ctrl+c" {
            self.is_over = true;
            return Vec::new();
        }
        self.error.clear();

        if self.input.is_some() {
            return self.on_input_key(key, &name);
        }
        if self.screen == Screen::Task {
            return self.on_task_key(key, &name);
        }
        if self.close_overlay(&name) {
            return Vec::new();
        }
        if self.done.is_some() {
            return self.on_done_key(&name);
        }
        if let Some(commands) = self.on_global_key(&name) {
            return commands;
        }
        match self.screen {
            Screen::Review => self.on_review_key(&name),
            Screen::Board => self.on_board_key(&name),
            Screen::Journal => self.on_journal_key(&name),
            Screen::Settings => self.on_settings_key(&name),
            Screen::Start => self.on_start_key(&name),
            Screen::Task => Vec::new(),
        }
    }

    /// Help, comparison and rule take every key while they are open.
    fn close_overlay(&mut self, key: &str) -> bool {
        if self.is_help {
            self.is_help = false;
            return true;
        }
        if self.overlay.is_some() {
            if matches!(key, "esc" | "q" | "V" | "enter") {
                self.overlay = None;
            }
            return true;
        }
        if self.rule.is_some() {
            if matches!(key, "esc" | "q" | "i") {
                self.rule = None;
            }
            return true;
        }
        false
    }

    /// Keys that work on every screen; None for the others.
    fn on_global_key(&mut self, key: &str) -> Option<Commands> {
        let commands = match key {
            "q" => {
                self.is_over = true;
                Vec::new()
            }
            "?" => {
                self.is_help = true;
                Vec::new()
            }
            "s" => self.show_start(),
            "w" if self.screen == Screen::Board => self.show_review(),
            "w" => {
                self.screen = Screen::Board;
                let mut commands = Self::load_batches();
                commands.extend(Self::load_home());
                commands
            }
            "tab" if self.screen != Screen::Review => self.show_review(),
            "o" => {
                self.screen = Screen::Journal;
                Self::load_journal()
            }
            "," => {
                self.screen = Screen::Settings;
                Self::load_settings()
            }
            "n" => self.open_task(),
            "esc" if matches!(self.screen, Screen::Journal | Screen::Settings) => self.show_start(),
            _ => return None,
        };
        Some(commands)
    }

    pub fn show_start(&mut self) -> Commands {
        self.screen = Screen::Start;
        Self::load_home()
    }

    fn show_review(&mut self) -> Commands {
        self.screen = Screen::Review;
        self.pick_batch()
    }

    /// The mouse selects on the review screen.
    fn on_mouse(&mut self, kind: MouseEventKind, x: usize, y: usize) -> Commands {
        if self.screen != Screen::Review {
            return Vec::new();
        }
        match kind {
            MouseEventKind::ScrollUp => self.scroll = self.scroll.saturating_sub(WHEEL),
            MouseEventKind::ScrollDown => self.scroll = self.scroll.saturating_add(WHEEL),
            MouseEventKind::Down(MouseButton::Left) => {
                return self.on_click(x, y);
            }
            _ => {}
        }
        Vec::new()
    }
}
