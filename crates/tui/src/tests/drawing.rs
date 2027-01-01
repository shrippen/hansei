use hansei_diff::{Row, RowKind, Seg};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use ratatui::layout::Rect;

use hansei_service::Api;

use super::{Tui, alone};
use crate::layout::paint;
use crate::model::Screen;

/// Control characters and joined signs in a note neither swallow text nor shift the line
/// between the two sides.
#[test]
fn odd_characters_in_a_diff() {
    const WIDTH: u16 = 61;
    // One sign of 25 cells.
    let wide = "क्".repeat(24) + "क ";
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    for odd in [
        "a\x1b[31m\x07\rb ",
        "👨\u{200d}👩\u{200d}👧 ",
        "⚠\u{fe0f}⚠\u{fe0f} ",
        "e\u{301} ",
        "سلام لا لا ",
        "ｶﾞｶﾞ ",
        &wide,
    ] {
        let text = format!("{odd}{LETTERS}");
        let seg = |text: &str| Seg {
            text: text.into(),
            changed: false,
        };
        let row = Row {
            kind: RowKind::Change,
            old_no: 1,
            new_no: 1,
            old: vec![seg(&text)],
            new: vec![seg(&text)],
            ..Row::default()
        };
        let lines = alone().draw_rows(&[row], WIDTH.into());
        let area = Rect::new(0, 0, WIDTH, lines.len().try_into().unwrap());
        let mut drawn = Buffer::empty(area);
        paint(&lines, area, &mut drawn);
        let letters = |from: u16, to: u16| -> String {
            let cells = (0..area.height).flat_map(|y| (from..to).map(move |x| (x, y)));
            let text: String = cells.map(|at| drawn[at].symbol()).collect();
            text.chars().filter(char::is_ascii_uppercase).collect()
        };
        assert_eq!(letters(0, WIDTH / 2), LETTERS, "{odd:?}");
        assert_eq!(letters(WIDTH / 2, WIDTH), LETTERS, "{odd:?}");
    }
}

/// Esc and a letter right after it can arrive as Alt with the letter; that decides nothing.
#[test]
fn alt_is_another_key() {
    let mut tui = Tui::review();
    for c in ['a', 'A', 'q'] {
        tui.key(KeyCode::Char(c), KeyModifiers::ALT);
    }
    assert!(!tui.is_over);
    assert_eq!(tui.screen, Screen::Review);
    assert!(tui.service.journal(1).unwrap().is_empty());
}
