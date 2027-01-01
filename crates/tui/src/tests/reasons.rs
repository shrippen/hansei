use hansei_batch::{Author, Message};

use super::Tui;
use crate::model::Input;

/// A reason chosen in the KDE app shows with its own name, never as another one or as its key.
#[test]
fn reason_names() {
    let mut tui = Tui::review();
    let cases = [
        ("unneeded", "[Unnötig]"),
        ("style", "[Stil]"),
        ("question", "[Rückfrage]"),
        ("gone", ""),
    ];
    for (code, wanted) in cases {
        tui.batch.as_mut().unwrap().thread = vec![Message {
            role: Author::User,
            text: "Borg.".into(),
            quick: code.into(),
            ..Message::default()
        }];
        let out = tui.shows(&[wanted, "Borg."]);
        assert!(
            !out.contains(code) && !out.contains("[Fakt falsch]"),
            "{out}"
        );
    }
}

/// The digits follow the list that is on screen: another one for rejecting than for feedback.
#[test]
fn reason_keys() {
    let mut tui = Tui::review();
    tui.press("r");
    let out = tui.shows(&["2 Unnötig"]);
    assert!(!out.contains("Rückfrage"), "{out}");
    tui.press("2");
    assert_eq!(tui.quick, "unneeded");
    tui.press("2");
    assert_eq!(tui.quick, "");

    tui.press("\x1bf");
    tui.shows(&["4 Rückfrage"]);
    tui.press("9");
    assert_eq!((tui.quick.as_str(), tui.line.text()), ("", "9"));

    tui.open_input(Input::Setting);
    tui.press("1");
    assert_eq!(tui.quick, "");
}

/// Rejecting stores the chosen reason.
#[test]
fn rejects_with_a_reason() {
    let mut tui = Tui::review();
    let path = tui.path.clone();
    tui.press("r2\n");
    let view = tui.batch.as_ref().unwrap();
    let file = view.batch.files.iter().find(|f| f.path == path).unwrap();
    assert_eq!(file.status, hansei_service::FileState::Skipped);
    tui.path = path;
    let again = tui.load_file();
    tui.run(again);
    assert_eq!(tui.file.as_ref().unwrap().hunks[0].rejected, "Unnötig");
}
