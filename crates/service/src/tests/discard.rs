//! Throwing a batch away while the AI still works on it.

use std::sync::mpsc::{self, Sender};

use super::*;

/// Makes the next run end only after a word from the test, however it was stopped.
fn hold(s: &Fixture) -> Sender<()> {
    let (release, gate) = mpsc::channel();
    let gate = Mutex::new(gate);
    s.brain.swap(move |_, _, _| {
        locked(&gate).recv_timeout(PATIENCE).unwrap();
        Err(LlmError::Cancelled)
    });
    release
}

fn stored(s: &Service, id: &str) -> (Status, bool) {
    let store = s.store();
    let batch = store.get(id).unwrap();
    (batch.status, batch.revising)
}

/// It stays away once its run has ended, instead of coming back as failed.
#[test]
fn discarded_task_stays_away() {
    let s = open();
    let release = hold(&s);
    let id = task(&s, "Secrets").id;
    s.discard(&id).unwrap();
    release.send(()).unwrap();
    eventually("the run goes on", || !s.is_running(&id));
    assert_eq!(stored(&s, &id), (Status::Discarded, false));
    assert!(s.batches().unwrap().is_empty(), "it is back");
}

/// A crash before the run ends must not leave it waiting: a start does not look at discarded
/// batches, and its notes could never be opened again.
#[test]
fn discarded_revision_waits_for_nothing() {
    let s = open();
    let id = wait(&s, &task(&s, "Secrets").id).batch.id;
    let release = hold(&s);
    s.feedback(comment(&id, "Borg")).unwrap();
    s.discard(&id).unwrap();
    let saved = stored(&s, &id);
    release.send(()).unwrap();
    assert_eq!(saved, (Status::Discarded, false));
    eventually("the run goes on", || !s.is_running(&id));
    assert_eq!(stored(&s, &id), (Status::Discarded, false));
}
