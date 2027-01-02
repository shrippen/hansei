//! Asking for a new proposal after you changed the note yourself.

use std::fs;

use super::*;

const MINE: &str = "# Nextcloud (Studio)";

/// A batch whose proposal no longer fits: you changed the same line of the note, and its title.
fn open_changed() -> (Fixture, String, PathBuf) {
    let s = open();
    let id = wait(&s, &task(&s, "Secrets").id).batch.id;
    let full = s.path(NEXTCLOUD);
    let mine = read(&full)
        .replacen("Elbfeuer-2026!", "Neuland-2026!", 1)
        .replacen("# Nextcloud", MINE, 1);
    fs::write(&full, mine).unwrap();
    let refused = s.decide_file(&id, NEXTCLOUD, Decision::Accepted);
    assert!(refused.is_err(), "the old proposal still fits: {refused:?}");
    (s, id, full)
}

fn ask(s: &Service, id: &str) -> FileView {
    s.regenerate(id, NEXTCLOUD, "").unwrap();
    wait(s, id);
    file_view(s, id, NEXTCLOUD)
}

/// The new proposal builds on your text, so it can be accepted and keeps what you wrote.
#[test]
fn new_proposal_fits_your_text() {
    let (s, id, full) = open_changed();
    let v = ask(&s, &id);
    assert!(
        !v.stale && v.hunks.len() == 2,
        "stale {}, {} changes, want the password and the backup line",
        v.stale,
        v.hunks.len()
    );
    accept(&s, &id, NEXTCLOUD);
    let note = read(&full);
    assert!(
        note.contains(MINE) && note.contains("siehe Vaultwarden") && !note.contains("Neuland"),
        "{note}"
    );
}

/// The AI sees both: what it proposed and the note as it is now.
#[test]
fn the_ai_sees_your_text() {
    let (s, id, _) = open_changed();
    let seen = Arc::new(Mutex::new(String::new()));
    let told = Arc::clone(&seen);
    s.brain.swap(move |_, prompt, _| {
        prompt.prompt.clone_into(&mut locked(&told));
        Ok("ok".into())
    });
    ask(&s, &id);
    let seen = locked(&seen).clone();
    let now = seen.split("<current_note>").nth(1).unwrap_or_default();
    assert!(
        seen.contains("<proposed_content>") && now.contains(MINE),
        "{seen}"
    );
    assert!(!seen.contains("Neuland"), "secret reached the model");
}

/// A version made for the old text would offer to remove yours.
#[test]
fn no_way_back_to_the_old_text() {
    let (s, id, _) = open_changed();
    assert_eq!(ask(&s, &id).oldest, 2);
    assert!(s.set_version(&id, NEXTCLOUD, 1).is_err(), "v1 is offered");
    s.set_version(&id, NEXTCLOUD, 2).unwrap();
}

/// Changed only while the AI works: the proposal and the versions before it stand on the same
/// text, so all of them can be chosen.
#[test]
fn change_during_run_keeps_versions() {
    let s = open();
    let id = wait(&s, &task(&s, "Secrets").id).batch.id;
    let full = s.path(NEXTCLOUD);
    let note = full.clone();
    s.brain.swap(move |cancel, prompt, call| {
        let out = script_model(cancel, prompt, call);
        fs::write(&note, read(&note).replacen("# Nextcloud", MINE, 1)).unwrap();
        out
    });
    assert!(ask(&s, &id).stale, "your change is not seen");
    s.set_version(&id, NEXTCLOUD, 1).unwrap();
    accept(&s, &id, NEXTCLOUD);
    assert!(read(&full).contains(MINE), "your text is lost");
}
