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
use std::panic;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use hansei_config::Style;
use hansei_service::{Api, Event};
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::Show;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event as Input, KeyEventKind,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::text::Text;
use ratatui::{DefaultTerminal, Terminal};

use crate::model::{Commands, Model, Msg};

/// How long the loop waits for a key before it looks for answers of the core.
const POLL: Duration = Duration::from_millis(40);
/// Ages and toasts move on even if nothing happens.
const TICK: Duration = Duration::from_secs(1);

/// Runs the interface until you leave it or `stop` is set, e.g. by a signal. Ctrl+C in your
/// editor reaches Hansei too and does not end it.
pub fn run(api: &Arc<dyn Api>, lang: &str, style: Style, stop: &Stop) -> io::Result<()> {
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
    while !model.is_over && !stop.is_set() {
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
            stop.interrupt.store(false, Ordering::Relaxed);
            screen.enter()?;
            start(api, &sender, model.update(message));
            drawn = None;
        }
    }
    Ok(())
}

/// Ends the interface from outside.
#[derive(Default)]
pub struct Stop {
    /// SIGINT: while your editor has the terminal it is not meant for Hansei.
    pub interrupt: Arc<AtomicBool>,
    pub end: Arc<AtomicBool>,
}

impl Stop {
    fn is_set(&self) -> bool {
        self.interrupt.load(Ordering::Relaxed) || self.end.load(Ordering::Relaxed)
    }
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
        restore_on_panic();
        Ok(Self { terminal: grab()? })
    }

    /// Takes the terminal again after [`Screen::leave`]. Not with a new `Screen`: dropping the
    /// old one would give it back once more.
    fn enter(&mut self) -> io::Result<()> {
        self.terminal = grab()?;
        Ok(())
    }

    fn draw(&mut self, model: &mut Model) -> io::Result<()> {
        self.terminal.draw(|frame| {
            let lines = model.view();
            frame.render_widget(Text::from(lines), frame.area());
        })?;
        Ok(())
    }

    fn leave(&mut self) {
        give_back();
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.leave();
    }
}

fn grab() -> io::Result<DefaultTerminal> {
    enable_raw_mode()?;
    let grabbed = execute!(
        stdout(),
        EnterAlternateScreen,
        EnableMouseCapture,
        EnableBracketedPaste
    );
    let terminal = grabbed.and_then(|()| Terminal::new(CrosstermBackend::new(stdout())));
    if terminal.is_err() {
        give_back();
    }
    terminal
}

fn give_back() {
    let _ = execute!(
        stdout(),
        DisableBracketedPaste,
        DisableMouseCapture,
        LeaveAlternateScreen,
        Show
    );
    let _ = disable_raw_mode();
}

/// A panic of this thread ends Hansei: its message has to be readable. Not with ratatui's own
/// start, which gives the terminal back for a panic in any thread while Hansei goes on.
fn restore_on_panic() {
    let interface = thread::current().id();
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if thread::current().id() == interface {
            give_back();
        }
        report(info);
    }));
}
