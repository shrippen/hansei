use hansei_service::Secrets;
use ratatui::crossterm::event::KeyCode;

use super::Tui;
use crate::model::{Commands, Msg};

/// What the core answers, without giving it to the interface yet.
fn answers(tui: &Tui, commands: Commands) -> Vec<Msg> {
    commands.into_iter().map(|ask| ask(&tui.service)).collect()
}

/// Each answer comes from a thread of its own. If the one with the secrets is late, they must
/// not show while they count as hidden.
#[test]
fn late_answer_shows_no_secrets() {
    let mut tui = Tui::review();
    let show = tui.model.update(Msg::Key(KeyCode::Char('z').into()));
    let hide = tui.model.update(Msg::Key(KeyCode::Char('z').into()));
    let (shown, hidden) = (answers(&tui, show), answers(&tui, hide));
    for answer in hidden.into_iter().chain(shown) {
        tui.send(answer);
    }
    assert_eq!(tui.secrets, Secrets::Masked);
    assert!(!tui.file.as_ref().unwrap().revealed, "secrets are open");

    tui.press("z");
    assert!(tui.file.as_ref().unwrap().revealed, "secrets stay hidden");
}
