use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Style};

use crate::field::Field;
use crate::text::text;
use crate::texts::TEXTS;
use crate::theme::Styles;

fn press(field: &mut Field, codes: &[KeyCode]) {
    for code in codes {
        field.on_key(KeyEvent::new(*code, KeyModifiers::NONE));
    }
}

fn drawn(field: &mut Field, width: usize, height: usize) -> Vec<String> {
    let lines = field.draw(width, height, Style::new());
    lines.iter().map(ToString::to_string).collect()
}

#[test]
fn edits_text() {
    let mut field = Field::default();
    field.insert("größer");
    press(
        &mut field,
        &[KeyCode::Left, KeyCode::Backspace, KeyCode::Char('ä')],
    );
    assert_eq!(field.text(), "größär");
    press(&mut field, &[KeyCode::Home, KeyCode::Delete, KeyCode::End]);
    press(&mut field, &[KeyCode::Enter, KeyCode::Char('x')]);
    assert_eq!(field.text(), "rößär\nx");

    let control = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    field.insert(" zwei wörter");
    field.on_key(control('w'));
    assert_eq!(field.text(), "rößär\nx zwei ");
    field.on_key(control('u'));
    assert_eq!(field.text(), "rößär\n");
}

/// The same keys as in a shell.
#[test]
fn edits_by_words() {
    let mut field = Field::default();
    let mut press = |code, modifiers| {
        field.on_key(KeyEvent::new(code, modifiers));
        field.text().to_owned()
    };
    let (alt, control) = (KeyModifiers::ALT, KeyModifiers::CONTROL);
    for c in "eins zwei drei".chars() {
        press(KeyCode::Char(c), KeyModifiers::NONE);
    }
    press(KeyCode::Char('b'), alt);
    press(KeyCode::Left, control);
    assert_eq!(press(KeyCode::Char('d'), alt), "eins  drei");
    assert_eq!(press(KeyCode::Char('h'), control), "eins drei");
    press(KeyCode::Char('f'), alt);
    assert_eq!(press(KeyCode::Backspace, alt), "eins ");
    press(KeyCode::Home, KeyModifiers::NONE);
    assert_eq!(press(KeyCode::Char('d'), control), "ins ");
}

#[test]
fn wraps_and_moves_by_rows() {
    let mut field = Field::default();
    field.insert("abcdefgh\nij");
    assert_eq!(drawn(&mut field, 5, 9), ["abcd", "efgh", "ij "]);
    assert_eq!(drawn(&mut field, 5, 2), ["efgh", "ij "]);
    press(&mut field, &[KeyCode::Up, KeyCode::Char('X')]);
    assert_eq!(field.text(), "abcdefXgh\nij");
}

/// A sign of several characters takes the cells it is drawn with.
#[test]
fn wraps_by_signs() {
    let mut field = Field::default();
    field.insert(&("⚠\u{fe0f}".repeat(3) + "ABCD"));
    assert_eq!(
        drawn(&mut field, 9, 9),
        ["⚠\u{fe0f}⚠\u{fe0f}⚠\u{fe0f}AB", "CD "]
    );
}

/// The cursor never stands inside a sign of several characters.
#[test]
fn moves_by_signs() {
    let mut field = Field::default();
    field.insert(&"⚠\u{fe0f}".repeat(2));
    press(&mut field, &[KeyCode::Left, KeyCode::Char('x')]);
    assert_eq!(field.text(), "⚠\u{fe0f}x⚠\u{fe0f}");
    press(&mut field, &[KeyCode::Delete]);
    assert_eq!(field.text(), "⚠\u{fe0f}x");
}

/// A key you type does not show.
#[test]
fn hides_secrets() {
    let mut field = Field::default();
    field.is_secret = true;
    field.insert("geheim");
    assert_eq!(drawn(&mut field, 20, 1), ["****** "]);
}

/// Both languages take the same values.
#[test]
fn texts_agree() {
    for (key, german, english) in TEXTS {
        let count = |text: &str| text.matches("{}").count();
        assert_eq!(count(german), count(english), "{key}");
    }
    assert_eq!(text("de", "hunk", &[&1, &3]), "Änderung 1/3");
    assert_eq!(text("en", "hunk", &[&1, &3]), "Change 1/3");
}

/// The Kante styles find all their colours in the palette.
#[test]
fn palette_is_complete() {
    for style in [
        hansei_config::Style::Kante,
        hansei_config::Style::KanteLight,
    ] {
        let styles = Styles::new(style);
        let all = [
            styles.base,
            styles.strong,
            styles.muted,
            styles.dim,
            styles.key,
            styles.add,
            styles.del,
            styles.border,
            styles.ok,
            styles.info,
            styles.warn,
            styles.tag,
            styles.fail,
            styles.hl,
            styles.selected,
            styles.bar,
        ];
        assert!(all.iter().all(|s| matches!(s.fg, Some(Color::Rgb(..)))));
        let backs = [
            styles.add_word,
            styles.del_word,
            styles.selected,
            styles.bar,
        ];
        assert!(backs.iter().all(|s| matches!(s.bg, Some(Color::Rgb(..)))));
    }
}
