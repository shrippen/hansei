use hansei_service::Api;
use hansei_update::Release;

use super::{CODENAME, Tui};
use crate::model::{Model, Screen, Target};
use crate::settings::rows;

#[test]
fn screens() {
    let mut tui = Tui::start();
    tui.shows(&["Alte Codenamen", "REGELKONFORM", "▌", "⏎ Batch erstellen"]);
    let id = tui.service.finding_batch(CODENAME, "").unwrap().id;
    tui.run(Model::load_batches());

    tui.press("\t");
    tui.shows(&[
        "Änderung 1/1",
        "SW-NAS01",
        "Nebelhorn",
        "FEEDBACK AN DIE KI",
    ]);
    assert_eq!(tui.batch_id, id);

    // Accept with the key: the file is written and the next one is shown.
    let first = tui.path.clone();
    tui.press("a");
    assert!(!tui.path.is_empty() && tui.path != first);
    tui.press("a");
    assert!(tui.done.is_some());
    tui.shows(&["Batch abgeschlossen", "2 Dateien · 2 angenommen"]);
    tui.press("\x1b");

    tui.press("w");
    tui.shows(&["ÜBERNOMMEN"]);
    tui.press("o");
    tui.shows(&["+1 -1"]);
    tui.press(",");
    tui.shows(&["gesperrt", "freigegeben", "PRÜFREGELN", "STIL"]);
    tui.press("n");
    tui.shows(&["Neuer Auftrag", "[ ] IT", "Ctrl+S Batch erstellen"]);
    tui.press("\x1b?");
    tui.shows(&["ÜBERALL"]);
    tui.press("\x1b");

    // A narrow terminal leaves panes out.
    tui.size(80, 24);
    tui.screen = Screen::Review;
    tui.draw();
}

/// No screen breaks at any size.
#[test]
fn every_size_fits() {
    let mut tui = Tui::review();
    for (width, height) in [
        (1, 1),
        (5, 3),
        (20, 8),
        (30, 50),
        (96, 12),
        (136, 9),
        (250, 60),
    ] {
        tui.size(width, height);
        for keys in [
            "s", " ", "\t", "r", "\x1b", "f", "\x1b", "m", "i", "\x1b", "w", "o", ",", "n", "\x1b",
            "?", "\x1b",
        ] {
            tui.press(keys);
            tui.draw();
        }
        tui.press("s ");
    }
}

#[test]
fn findings_mouse_and_journal() {
    let mut tui = Tui::start();

    // Space shows the findings of a check below its row.
    let home = tui.home.as_ref().unwrap();
    tui.row = home
        .findings
        .iter()
        .position(|f| f.rule == CODENAME)
        .unwrap();
    tui.press(" ");
    tui.shows(&["▾", ".md"]);

    // Enter creates the batch; a second Enter opens it instead of a duplicate.
    tui.press("\n");
    let first = tui.batch_id.clone();
    tui.press("s\n");
    assert_eq!((&tui.batch_id, tui.batches.len()), (&first, 1));

    // A click on the second file of the list opens it.
    tui.size(160, 40);
    tui.draw();
    let other = tui.hits.iter().find_map(|hit| match &hit.target {
        Target::File(path) if *path != tui.path => Some((hit.x.0 + 1, hit.y, path.clone())),
        _ => None,
    });
    let (x, y, path) = other.unwrap();
    let commands = tui.on_click(x, y);
    tui.run(commands);
    assert_eq!(tui.path, path);

    // Enter in the journal shows what a write changed.
    tui.press("Ao\n");
    let overlay = tui.overlay.as_ref().unwrap();
    assert!(overlay.title.starts_with(&path), "{}", overlay.title);
    tui.shows(&["SW-NAS01"]);

    // Undo takes the write back.
    tui.press("\x1bu");
    tui.shows(&["zurückgesetzt"]);
}

/// A newer release shows on the start page until you hide it.
#[test]
fn update_line() {
    let mut tui = Tui::start();
    tui.home.as_mut().unwrap().update = Some(Release {
        version: "9.9.9".into(),
        url: "https://example/9.9.9".into(),
    });
    tui.shows(&["9.9.9 ist da · u ausblenden · https://example/9.9.9"]);
    tui.press("u");
    assert!(tui.home.as_ref().unwrap().update.is_none());
}

#[test]
fn update_setting() {
    let mut tui = Tui::start();
    tui.press(",");
    let settings = tui.settings.as_mut().unwrap();
    (settings.update_offered, settings.update_check) = (true, true);
    tui.settings_row = rows(settings).len() - 1;
    tui.press(" ");
    assert!(!tui.settings.as_ref().unwrap().update_check);
}

/// A folder covers its sub folders; the provider and the template change with a key.
#[test]
fn new_task() {
    let mut tui = Tui::start();
    tui.press("n");
    tui.control('t');
    assert_eq!(tui.task.text(), "Ersetze alte Hostnamen durch die neuen");
    tui.press("\t ");
    let all = tui.status.as_ref().unwrap().scopes.len();
    let out = tui.shows(&["[x] IT", "Tokens"]);
    assert_eq!(out.matches("[x]").count(), all);
    tui.press(" ");
    assert!(tui.picked.is_empty());
}
