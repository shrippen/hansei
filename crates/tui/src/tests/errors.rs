use std::fs;
use std::sync::mpsc::channel;
use std::time::Duration;

use hansei_service::{Event, EventKind};

use super::Tui;
use crate::model::{Model, Msg};

fn event(kind: EventKind, text: &str) -> Event {
    Event {
        kind,
        batch: String::new(),
        text: text.into(),
        path: String::new(),
    }
}

/// A decision that cannot be saved shows in the footer and stays on the batch.
#[test]
fn failed_save_is_shown() {
    let mut tui = Tui::review();
    // A file takes the place of the batch folder: nothing can be saved any more.
    let batches = tui.dir.path().join("batches");
    fs::remove_dir_all(&batches).unwrap();
    fs::write(&batches, "").unwrap();

    tui.press("a");
    assert!(tui.error.contains("nicht gespeichert"), "{}", tui.error);
    tui.error.clear();
    let again = tui.load_batch();
    tui.run(again);
    tui.shows(&["nicht gespeichert"]);
}

/// Errors of runs in the background arrive as events, a lost daemon as the end of them.
#[test]
fn background_errors_are_shown() {
    let mut tui = Tui::start();
    tui.send(Msg::Event(event(EventKind::Error, "nicht gespeichert")));
    assert_eq!(tui.error, "nicht gespeichert");

    let (events, source) = channel();
    let (sender, messages) = channel();
    drop(events);
    crate::forward(source, sender, tui.t("disconnected", &[]));
    tui.send(messages.recv_timeout(Duration::from_secs(5)).unwrap());
    assert!(tui.error.contains("Verbindung"), "{}", tui.error);
}

/// A long error must not push the diff out of a small window or crash the terminal.
#[test]
fn long_error_fits_small_window() {
    let mut tui = Tui::review();
    tui.size(80, 24);
    tui.batch.as_mut().unwrap().batch.error = "Serverantwort ".repeat(150);
    tui.shows(&["Serverantwort", "Nebelhorn"]);
    for height in 1..24 {
        tui.size(80, height);
        tui.draw();
    }
}

/// Andon's findings arrive after the first page; the vault event brings them in.
#[test]
fn vault_event_reloads() {
    let mut tui = Tui::review();
    tui.run(Model::load_findings());
    tui.home.as_mut().unwrap().findings.clear();
    tui.findings.as_mut().unwrap().report.findings.clear();
    tui.send(Msg::Event(event(EventKind::Vault, "")));
    assert!(!tui.home.as_ref().unwrap().findings.is_empty());
    assert!(!tui.findings.as_ref().unwrap().report.findings.is_empty());
}

/// Only the end of what the AI writes stays, also with characters of several bytes.
#[test]
fn ai_text_keeps_its_end() {
    let mut tui = Tui::start();
    for _ in 0..300 {
        tui.send(Msg::Event(event(EventKind::Ai, "äöü")));
    }
    let text = &tui.ai_text[""];
    assert_eq!(text.chars().count(), 400);
    assert!(text.ends_with("äöü"));
}
