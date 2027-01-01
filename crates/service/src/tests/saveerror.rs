use std::fs;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};

use hansei_batch::{Suggestion, SuggestionStatus};

use super::*;
use crate::{Event, EventKind, Verdict};

const BATCHES: &str = "batches";
const NOT_SAVED: &str = "nicht gespeichert";

/// Makes every save of a batch fail: a file takes the place of the batch folder. (File
/// permissions would not do: the CI runs as root.)
fn break_store(data: &Path) {
    let dir = data.join(BATCHES);
    fs::rename(&dir, dir.with_extension("away")).unwrap();
    fs::write(&dir, "").unwrap();
}

/// A service with an AI that waits for a value on the gate before each run.
fn open_gated() -> (Fixture, SyncSender<()>) {
    let (gate, waiting) = mpsc::sync_channel::<()>(8);
    let waiting = Mutex::new(waiting);
    let brain = Brain::new(move |cancel, prompt, call| {
        loop {
            match locked(&waiting).recv_timeout(POLL) {
                Ok(()) => break,
                Err(RecvTimeoutError::Disconnected) => return Err(LlmError::Cancelled),
                Err(RecvTimeoutError::Timeout) if cancel.is_cancelled() => {
                    return Err(LlmError::Cancelled);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        script_model(cancel, prompt, call)
    });
    (open_with(brain), gate)
}

/// Waits for an error event that names the failed save.
fn want_error(events: &Receiver<Event>) {
    loop {
        let event = events
            .recv_timeout(PATIENCE)
            .expect("no error event for the failed save");
        if event.kind == EventKind::Error && event.text.contains(NOT_SAVED) {
            return;
        }
    }
}

fn want_unsaved(sum: &BatchSummary) {
    assert!(
        sum.error.contains(NOT_SAVED),
        "batch does not say it is unsaved: error = {:?}",
        sum.error
    );
}

#[test]
fn create_reports_failed_save() {
    let (s, gate) = open_gated();
    let (events, _stop) = s.subscribe();
    let sum = task(&s, "Secrets");
    break_store(s.data.path());
    gate.send(()).unwrap();
    let b = wait(&s, &sum.id);
    want_error(&events);
    want_unsaved(&b.batch);
}

#[test]
fn revision_reports_failed_save() {
    let (s, gate) = open_gated();
    gate.send(()).unwrap();
    let sum = task(&s, "Secrets");
    wait(&s, &sum.id);
    let (events, _stop) = s.subscribe();
    s.feedback(comment(&sum.id, "Backup läuft über Borg."))
        .unwrap();
    break_store(s.data.path());
    gate.send(()).unwrap();
    let b = wait(&s, &sum.id);
    want_error(&events);
    want_unsaved(&b.batch);
}

/// The next save that works takes the notice away again.
#[test]
fn saved_again_clears_notice() {
    let (s, gate) = open_gated();
    let sum = task(&s, "Secrets");
    break_store(s.data.path());
    gate.send(()).unwrap();
    let b = wait(&s, &sum.id);
    want_unsaved(&b.batch);

    let batches = s.data.path().join(BATCHES);
    fs::remove_file(&batches).unwrap();
    fs::rename(batches.with_extension("away"), &batches).unwrap();
    let id = b.batch.id;
    let fv = file_view(&s, &id, NEXTCLOUD);
    let res = s
        .decide(&id, NEXTCLOUD, &fv.hunks[0].id, Decision::Accepted, "")
        .unwrap();
    assert_eq!(res.batch.error, "", "after a good save");
}

/// Gives a finished batch a suggestion and returns its ID and the length of its thread.
fn suggested(s: &Fixture, gate: &SyncSender<()>) -> (String, usize) {
    gate.send(()).unwrap();
    let sum = task(s, "Secrets");
    wait(s, &sum.id);
    let mut store = s.store();
    let batch = store.get_mut(&sum.id).unwrap();
    batch.suggestions = vec![Suggestion {
        id: "s1".into(),
        text: "Kein Restic".into(),
        status: SuggestionStatus::Open,
        ..Suggestion::default()
    }];
    (sum.id, batch.thread.len())
}

#[test]
fn suggestion_reports_failed_save() {
    let (s, gate) = open_gated();
    let (id, _) = suggested(&s, &gate);
    break_store(s.data.path());
    assert!(
        s.suggestion(&id, "s1", Verdict::Dismiss).is_err(),
        "dismissing a suggestion reported no error"
    );
}

/// A batch whose note could not be written and which could not be saved names both errors.
#[test]
fn decide_reports_both_errors() {
    let (s, gate) = open_gated();
    gate.send(()).unwrap();
    let b = wait(&s, &task(&s, "Secrets").id);
    let fv = file_view(&s, &b.batch.id, NEXTCLOUD);

    // The changed line is gone from the note, so the change no longer fits.
    fs::write(s.path(NEXTCLOUD), "# Nextcloud\n").unwrap();
    break_store(s.data.path());
    let result = s.decide(
        &b.batch.id,
        NEXTCLOUD,
        &fv.hunks[0].id,
        Decision::Accepted,
        "",
    );
    let err = result.expect_err("no error").to_string();
    assert!(
        err.contains("passt nicht mehr") && err.contains(NOT_SAVED),
        "err = {err}"
    );
}

/// At start nobody listens yet: the first front end that subscribes gets the error.
#[test]
fn restart_reports_failed_save() {
    let (s, _gate) = open_gated();
    let sum = task(&s, "Secrets");
    let name = format!("{}.yaml", sum.id);
    let raw = fs::read(s.data.path().join(BATCHES).join(&name)).unwrap();

    // A second data folder with the interrupted batch, whose temporary file cannot be
    // written.
    let next = tempfile::tempdir().unwrap();
    let batches = next.path().join(BATCHES);
    fs::create_dir_all(batches.join(format!("{name}.tmp"))).unwrap();
    fs::write(batches.join(&name), raw).unwrap();
    let vault = hansei_testvault::new();
    let r = Service::open(vault.config.clone(), options(next.path())).unwrap();
    let (events, stop) = r.subscribe();
    want_error(&events);
    let list = r.batches().unwrap();
    drop(stop);
    r.close();
    want_unsaved(&list[0]);
}

/// A batch that could not be stored must not stay behind as "working" for ever.
#[test]
fn unstored_task_leaves_nothing() {
    let (s, _gate) = open_gated();
    break_store(s.data.path());
    let input = TaskInput {
        instruction: "Secrets".into(),
        ..TaskInput::default()
    };
    assert!(s.task(input).is_err(), "task reported no error");
    let list = s.batches().unwrap();
    assert!(list.is_empty(), "{} batches left behind", list.len());
}

/// The check a batch comes from is in its first save, not in a second one that may fail.
#[test]
fn finding_batch_keeps_rule() {
    let (s, _gate) = open_gated();
    let sum = s.finding_batch("secret", "").unwrap();
    let file = s.data.path().join(BATCHES).join(format!("{}.yaml", sum.id));
    let raw = read(&file);
    assert!(
        sum.rule == "secret" && raw.contains("rule: secret"),
        "rule {:?}, stored:\n{raw}",
        sum.rule
    );
}

/// An action that reports an error and starts nothing must leave the batch as it was: a
/// suggestion stays open, feedback does not leave the batch waiting for an AI run.
#[test]
fn failed_action_changes_nothing() {
    let (s, gate) = open_gated();
    let (id, thread) = suggested(&s, &gate);
    break_store(s.data.path());

    assert!(
        s.suggestion(&id, "s1", Verdict::Accept).is_err(),
        "accepting a suggestion reported no error"
    );
    assert!(
        s.feedback(comment(&id, "Borg")).is_err(),
        "feedback reported no error"
    );
    let v = s.batch(&id).unwrap();
    assert_eq!(v.suggestions[0].status, SuggestionStatus::Open);
    assert!(
        !v.batch.revising && v.thread.len() == thread,
        "revising = {}, {} messages, want {thread}",
        v.batch.revising,
        v.thread.len()
    );
}
