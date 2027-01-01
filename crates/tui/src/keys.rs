use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The name of a key as the screens use it, e.g. "j", "J", "ctrl+s", "esc", " ".
pub fn name(key: KeyEvent) -> String {
    let base = match key.code {
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Esc => "esc".into(),
        KeyCode::Enter => "enter".into(),
        KeyCode::Tab => "tab".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Left => "left".into(),
        KeyCode::Right => "right".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::PageUp => "pgup".into(),
        KeyCode::PageDown => "pgdown".into(),
        _ => String::new(),
    };
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return format!("ctrl+{base}");
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        return format!("alt+{base}"); // no screen knows one: Esc and "a" can arrive as Alt+A
    }
    base
}
