mod costs;
mod drawing;
mod errors;
mod field;
mod folds;
mod reasons;
mod screens;
mod secrets;

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use hansei_config::Style;
use hansei_secrets::Memory;
use hansei_service::{Api, Options, Service};
use hansei_testvault::TestVault;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::TempDir;

use crate::layout::cells;
use crate::model::{Commands, Model, Msg, Screen};

const CODENAME: &str = "codename";

/// The interface on a service with a test vault.
struct Tui {
    model: Model,
    service: Service,
    dir: TempDir,
    _vault: TestVault,
}

impl Deref for Tui {
    type Target = Model;

    fn deref(&self) -> &Model {
        &self.model
    }
}

impl DerefMut for Tui {
    fn deref_mut(&mut self) -> &mut Model {
        &mut self.model
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        self.service.close();
    }
}

impl Tui {
    /// Just started, 150 × 40.
    fn start() -> Self {
        let vault = hansei_testvault::new();
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            data_dir: dir.path().to_owned(),
            lang: "de".into(),
            keys: Box::new(Memory::default()),
            ..Options::default()
        };
        let service = Service::open(vault.config.clone(), options).unwrap();
        let mut tui = Self {
            model: Model::new("de", Style::Kante),
            service,
            dir,
            _vault: vault,
        };
        tui.size(150, 40);
        tui.run(Model::start());
        tui
    }

    /// The review screen with one batch of a check.
    fn review() -> Self {
        let mut tui = Self::start();
        tui.service.finding_batch(CODENAME, "").unwrap();
        tui.size(200, 50);
        tui.run(Model::load_batches());
        tui.press("\t");
        tui
    }

    fn size(&mut self, width: u16, height: u16) {
        self.model.update(Msg::Size(width, height));
    }

    /// Runs commands one after the other, also those that follow from them.
    fn run(&mut self, commands: Commands) {
        for command in commands {
            let message = command(&self.service);
            let next = self.model.update(message);
            self.run(next);
        }
    }

    fn send(&mut self, message: Msg) {
        let commands = self.model.update(message);
        self.run(commands);
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.send(Msg::Key(KeyEvent::new(code, modifiers)));
    }

    /// Presses keys; "\n" is Enter, "\t" Tab, "\x1b" Escape.
    fn press(&mut self, keys: &str) {
        for c in keys.chars() {
            let code = match c {
                '\n' => KeyCode::Enter,
                '\t' => KeyCode::Tab,
                '\x1b' => KeyCode::Esc,
                c => KeyCode::Char(c),
            };
            self.key(code, KeyModifiers::NONE);
        }
    }

    fn control(&mut self, c: char) {
        self.key(KeyCode::Char(c), KeyModifiers::CONTROL);
    }

    /// The screen as text; it always fills the terminal exactly.
    fn draw(&mut self) -> String {
        let lines = self.model.view();
        if self.height > 5 {
            assert_eq!(lines.len(), self.height);
        }
        let lines: Vec<String> = lines.iter().map(ToString::to_string).collect();
        for line in &lines {
            assert_eq!(cells(line), self.width, "{line:?}");
        }
        lines.join("\n")
    }

    /// Draws and checks that all of this is there.
    fn shows(&mut self, wanted: &[&str]) -> String {
        let out = self.draw();
        for text in wanted {
            assert!(out.contains(text), "no {text:?} in\n{out}");
        }
        out
    }
}

/// A model that is not connected to anything.
fn alone() -> Model {
    let mut model = Model::new("de", Style::Kante);
    model.update(Msg::Size(80, 40));
    model
}

/// Every command of the interface runs on a thread of its own.
#[test]
fn commands_reach_other_threads() {
    fn is_shared<T: Send + Sync>(_: &T) {}
    let tui = Tui::start();
    let api: Arc<dyn Api> = Arc::new(tui.service.clone());
    is_shared(&api);
    assert_eq!(tui.screen, Screen::Start);
}
