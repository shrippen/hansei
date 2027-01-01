//! Hansei in the terminal. It uses [`Api`], so it runs the core in-process or talks to a
//! running daemon; every feature of the KDE app is here too.

mod board;
mod diff_view;
mod external;
mod field;
mod input;
mod journal;
mod keys;
mod layout;
mod model;
mod review;
mod review_view;
mod settings;
mod settings_view;
mod start;
mod task;
#[cfg(test)]
mod tests;
mod text;
mod texts;
mod theme;
mod thread_view;
mod update;
mod view;

use std::io::{self, stdout};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use hansei_config::Style;
use hansei_service::{Api, Event};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event as Input, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::text::Text;

use crate::model::{Commands, Model, Msg};

/// How long the loop waits for a key before it looks for answers of the core.
const POLL: Duration = Duration::from_millis(40);
/// Ages and toasts move on even if nothing happens.
const TICK: Duration = Duration::from_secs(1);

/// Runs the interface until you leave it or `stop` is set.
pub fn run(api: &Arc<dyn Api>, lang: &str, style: Style, stop: &AtomicBool) -> io::Result<()> {
    let mut screen = Screen::open()?;
    let (sender, messages) = channel();
    let (events, _stop) = api.subscribe();
    forward(
        events,
        sender.clone(),
        text::text(lang, "disconnected", &[]),
    );

    let mut model = Model::new(lang, style);
    let size = screen.terminal.size()?;
    model.update(Msg::Size(size.width, size.height));
    start(api, &sender, Model::start());
    let mut drawn: Option<Instant> = None;
    while !model.is_over && !stop.load(Ordering::Relaxed) {
        if drawn.is_none_or(|at| at.elapsed() >= TICK) {
            screen.draw(&mut model)?;
            drawn = Some(Instant::now());
        }
        for message in next_messages(&messages)? {
            start(api, &sender, model.update(message));
            drawn = None;
        }
        if let Some(what) = model.external.take() {
            screen.leave();
            let message = external::edit(api.as_ref(), &what, model.layout());
            screen.enter()?;
            start(api, &sender, model.update(message));
            drawn = None;
        }
    }
    Ok(())
}

/// Runs commands in the background; their messages come back through the channel.
fn start(api: &Arc<dyn Api>, sender: &Sender<Msg>, commands: Commands) {
    for command in commands {
        let (api, sender) = (Arc::clone(api), sender.clone());
        thread::spawn(move || {
            let _ = sender.send(command(api.as_ref()));
        });
    }
}

/// Hands the events of the core on, and says when they end.
fn forward(events: Receiver<Event>, sender: Sender<Msg>, lost: String) {
    thread::spawn(move || {
        for event in events {
            if sender.send(Msg::Event(event)).is_err() {
                return;
            }
        }
        let _ = sender.send(Msg::Failed(lost));
    });
}

/// What you did and what the core answered since the last look.
fn next_messages(answers: &Receiver<Msg>) -> io::Result<Vec<Msg>> {
    let mut messages: Vec<Msg> = answers.try_iter().collect();
    let mut patience = if messages.is_empty() {
        POLL
    } else {
        Duration::ZERO
    };
    while event::poll(patience)? {
        patience = Duration::ZERO;
        match event::read()? {
            Input::Key(key) if key.kind != KeyEventKind::Release => messages.push(Msg::Key(key)),
            Input::Mouse(mouse) => messages.push(Msg::Mouse(mouse)),
            Input::Paste(text) => messages.push(Msg::Paste(text)),
            Input::Resize(width, height) => messages.push(Msg::Size(width, height)),
            _ => {}
        }
    }
    Ok(messages)
}

/// The terminal while Hansei has it; it gets it back in every case.
struct Screen {
    terminal: DefaultTerminal,
}

impl Screen {
    fn open() -> io::Result<Self> {
        let terminal = ratatui::try_init()?;
        let mut screen = Self { terminal };
        screen.grab_input()?;
        Ok(screen)
    }

    /// Takes the terminal again after [`Screen::leave`]. Not with a new `Screen`: dropping the
    /// old one would give it back once more.
    fn enter(&mut self) -> io::Result<()> {
        self.terminal = ratatui::try_init()?;
        self.grab_input()
    }

    fn grab_input(&mut self) -> io::Result<()> {
        execute!(stdout(), EnableMouseCapture, EnableBracketedPaste)
    }

    fn draw(&mut self, model: &mut Model) -> io::Result<()> {
        self.terminal.draw(|frame| {
            let lines = model.view();
            frame.render_widget(Text::from(lines), frame.area());
        })?;
        Ok(())
    }

    fn leave(&mut self) {
        let _ = execute!(stdout(), DisableMouseCapture, DisableBracketedPaste);
        ratatui::restore();
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.leave();
    }
}
