use hansei_service::Api;
use hansei_stats::MonthCost;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};

use super::Tui;
use crate::model::{Input, Msg};

/// The start page names sum, limit and what the bars mean; without costs there is no section.
#[test]
fn cost_lines() {
    let mut tui = Tui::start();
    assert!(!tui.draw().contains("KI-KOSTEN"));

    let home = tui.home.as_mut().unwrap();
    home.month_limit = 5.0;
    home.costs = vec![MonthCost {
        currency: "EUR".into(),
        sum: 5.5,
        days: vec![1.5, 0.0, 4.0],
    }];
    tui.shows(&[
        "KI-KOSTEN DIESEN MONAT",
        "5.50 EUR von 5.00 EUR",
        "Grenze erreicht",
        "1. ▃▁█ 3.",
        "je Tag, höchstens 4.00 EUR",
    ]);
}

/// Enter on the last row edits the limit; a comma is fine, text is not.
#[test]
fn edit_month_limit() {
    let mut tui = Tui::start();
    tui.press(",");
    tui.press(&"j".repeat(99));
    let cases = [
        ("12,5", 12.5),
        ("viel", 12.5),
        ("nan", 12.5),
        ("inf", 12.5),
        ("-3", 12.5),
        ("0", 0.0),
    ];
    for (text, wanted) in cases {
        tui.press("\n");
        tui.line.set(text);
        tui.press("\n");
        let limit = tui.service.settings().unwrap().month_limit;
        assert!((limit - wanted).abs() < f64::EPSILON, "{text}: {limit}");
    }
}

/// A refused task comes back when the task screen opens again.
#[test]
fn refused_task_keeps_text() {
    const TEXT: &str = "Alte Namen ersetzen";
    let mut tui = Tui::start();
    tui.press("n");
    tui.task.set(TEXT);
    // Not an allowed folder: refused before any run.
    tui.picked.insert("fehlt".into());
    tui.status.as_mut().unwrap().scopes = vec!["fehlt".into()];
    tui.key(KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert!(tui.error.contains("fehlt"), "{}", tui.error);
    tui.press("n");
    assert_eq!(tui.task.text(), TEXT);
}

/// Refused feedback waits there, too: a batch that may not go out any more asks for a task.
#[test]
fn refused_feedback_keeps_text() {
    let mut tui = Tui::review();
    tui.open_input(Input::Feedback);
    tui.line.set("Bitte kürzer");
    tui.batch_id = "fehlt".into(); // refused before any run
    tui.press("\nn");
    assert_eq!(tui.task.text(), "Bitte kürzer");
}

/// A second refusal adds to the text that waits, one without text leaves it.
#[test]
fn refused_texts_add_up() {
    let mut tui = Tui::start();
    for text in ["Alte Namen ersetzen", "Bitte kürzer", ""] {
        tui.send(Msg::Refused {
            error: "refused".into(),
            text: text.into(),
        });
    }
    tui.press("n");
    assert_eq!(tui.task.text(), "Alte Namen ersetzen\n\nBitte kürzer");
}
