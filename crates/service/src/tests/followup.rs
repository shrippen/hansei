use std::fs;
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;

use hansei_andon::MISSING;
use hansei_batch::Status;

use super::andonnew::NEW_NOTE;
use super::fake::{complete, missing, open_andon, unchanged};
use super::*;

const FIRST: &str = "# Kometa\n\n## Fallen\n";
const SECOND: &str = "# Kometa\n\n## Fallen\nPort 80 belegt.\n";
const THIRD: &str = "# Kometa\n\n## Fallen\nPort 80 belegt.\n\n## Restore\nAus restic.\n";

fn propose(call: &mut Call, content: &str, summary: &str) -> String {
    let edit = json!({"path": NEW_NOTE, "content": content, "summary": summary});
    call("propose_edit", edit).0
}

/// Accepts a new note first and answers the AI's question about it afterwards.
fn open_answered() -> (Fixture, String, PathBuf) {
    let b = open_andon(complete(vec![missing("kometa")]), unchanged);
    let s = b.s;
    let runs = AtomicUsize::new(0);
    s.brain.swap(move |_, prompt, call| {
        let run = runs.fetch_add(1, Ordering::SeqCst);
        if run == 0 {
            propose(call, FIRST, "neu");
            call("ask_user", json!({"question": "Fallen?"}));
            return Ok("ok".into());
        }
        if !prompt.prompt.contains(r#"status="applied""#) {
            let told = prompt.prompt;
            return Err(LlmError::Provider(format!(
                "the AI does not hear that the note is written:\n{told}"
            )));
        }
        let text = if run > 1 { THIRD } else { SECOND };
        propose(call, text, "Fallen");
        Ok("eingetragen".into())
    });
    let sum = s.finding_batch(MISSING, "").unwrap();
    wait(&s, &sum.id);
    accept(&s, &sum.id, NEW_NOTE);
    s.feedback(comment(&sum.id, "Port 80 belegt")).unwrap();
    wait(&s, &sum.id);
    let full = s.path(NEW_NOTE);
    (s, sum.id, full)
}

fn undo_file(s: &Service, id: &str) {
    s.undo_file(id, NEW_NOTE).unwrap();
}

/// An answer after accepting becomes a new proposal on top of the written note; undoing the
/// batch takes both writes back.
#[test]
fn answer_after_accept() {
    let (s, id, full) = open_answered();
    assert_eq!(
        status(&s, &id),
        (FileStatus::Open, Status::Review),
        "the answer is lost"
    );
    assert_eq!(read(&full), FIRST, "written without being accepted");
    let v = s.file(&id, NEW_NOTE, UNIFIED, Secrets::Revealed).unwrap();
    assert_eq!(v.hunks.len(), 1, "want only the answer");
    accept(&s, &id, NEW_NOTE);
    assert_eq!(read(&full), SECOND);
    s.undo_batch(&id).unwrap();
    assert!(!full.exists(), "the first write stays");
}

/// Rejecting the addition leaves the note as it was accepted, and it can still be undone.
#[test]
fn reject_answer() {
    let (s, id, full) = open_answered();
    reject(&s, &id, NEW_NOTE);
    assert_eq!(status(&s, &id), (FileStatus::Applied, Status::Done));
    assert_eq!(read(&full), FIRST);
    undo_file(&s, &id);
    assert!(!full.exists(), "not undone");
}

/// Each undo takes back one write. The addition is open again, and your own edit between the
/// two writes survives.
#[test]
fn undo_step_by_step() {
    let (s, id, full) = open_answered();
    let mine = format!("{FIRST}\n## Restore\nMeins.\n");
    fs::write(&full, &mine).unwrap();
    accept(&s, &id, NEW_NOTE);
    let list = s.journal(0).unwrap();
    assert!(
        list.len() == 2 && !list[0].covered && list[1].covered,
        "only the last write can be undone: {list:?}"
    );
    undo_file(&s, &id);
    assert_eq!(status(&s, &id), (FileStatus::Open, Status::Review));
    assert!(
        s.undo_batch(&id).is_err(),
        "undone although you changed the note in between"
    );
    accept(&s, &id, NEW_NOTE);
    let got = read(&full);
    assert!(
        got.contains("Meins."),
        "accepting again removed your own text: {got:?}"
    );
    undo_file(&s, &id);
    assert_eq!(read(&full), mine);
}

/// Opening the addition again does not forget the first write.
#[test]
fn reopen_keeps_first_write() {
    let (s, id, full) = open_answered();
    s.reopen(&id, NEW_NOTE).unwrap();
    reject(&s, &id, NEW_NOTE);
    let (file, _) = status(&s, &id);
    assert_eq!(file, FileStatus::Applied, "but the note is in the vault");
    s.undo_batch(&id).unwrap();
    assert!(!full.exists(), "not undone");

    // A file of an older version kept the entry of its undone write.
    let entry = s.0.journal.list(0)[0].id.clone();
    s.store().get_mut(&id).unwrap().files[0].journal = entry;
    s.reopen(&id, NEW_NOTE).unwrap();
    reject(&s, &id, NEW_NOTE);
    let (file, _) = status(&s, &id);
    assert_eq!(file, FileStatus::Skipped, "but nothing is written");
}

/// A rejected note stays rejected: the AI hears it instead of "stored".
#[test]
fn answer_after_reject() {
    let b = open_andon(complete(vec![missing("kometa")]), unchanged);
    let s = &b.s;
    let said = Arc::new(Mutex::new(String::new()));
    let heard = Arc::clone(&said);
    s.brain.swap(move |_, _, call| {
        let before = locked(&heard).clone();
        let out = propose(call, &format!("{FIRST}{before}"), "neu");
        *locked(&heard) = out;
        Ok("ok".into())
    });
    let sum = s.finding_batch(MISSING, "").unwrap();
    wait(s, &sum.id);
    reject(s, &sum.id, NEW_NOTE);
    s.feedback(comment(&sum.id, "Port 80 belegt")).unwrap();
    wait(s, &sum.id);
    let said = locked(&said).clone();
    assert!(said.contains("rejected"), "the AI heard {said:?}");
}

/// Accepts the first addition and has the AI propose the second one.
fn add_after(s: &Service, id: &str) {
    accept(s, id, NEW_NOTE);
    s.feedback(comment(id, "Aus restic")).unwrap();
    wait(s, id);
}

/// With two additions, undo offers again what it took back, and what was still open with it.
/// A rejected one does not come back.
#[test]
fn undo_second_addition() {
    let cases = [
        ("open", None, 1, THIRD),
        ("rejected", Some(Decision::Rejected), 1, SECOND),
        ("accepted", Some(Decision::Accepted), 2, THIRD),
    ];
    for (name, decision, undos, want) in cases {
        let (s, id, full) = open_answered();
        add_after(&s, &id);
        if let Some(decision) = decision {
            s.decide_file(&id, NEW_NOTE, decision).unwrap();
        }

        for _ in 0..undos {
            undo_file(&s, &id);
        }
        assert_eq!(read(&full), FIRST, "{name}: note after undo");
        accept(&s, &id, NEW_NOTE);
        assert_eq!(read(&full), want, "{name}: note after accepting again");
    }
}

/// Your own text between the additions is neither lost nor written twice.
#[test]
fn undo_with_own_text() {
    const OWN: &str = "\n## Eigenes\nMeins.\n";
    let (s, id, full) = open_answered();
    fs::write(&full, format!("{FIRST}{OWN}")).unwrap();
    accept(&s, &id, NEW_NOTE);
    undo_file(&s, &id);
    let v = s.file(&id, NEW_NOTE, UNIFIED, Secrets::Revealed).unwrap();
    assert!(
        !v.stale && v.hunks.len() == 1,
        "stale {}, {} changes, want only the answer",
        v.stale,
        v.hunks.len()
    );
    accept(&s, &id, NEW_NOTE);
    assert_eq!(read(&full), format!("{SECOND}{OWN}"));
}

/// Undone while the AI works on the written text: what it proposes then stands on the text
/// before that write, so the taken-back part is offered again.
#[test]
fn undo_during_run() {
    let (s, id, full) = open_answered();
    accept(&s, &id, NEW_NOTE);
    let (is_undone, gate) = mpsc::channel::<()>();
    let gate = Mutex::new(gate);
    s.brain.swap(move |_, _, call| {
        propose(call, THIRD, "Restore");
        locked(&gate).recv_timeout(PATIENCE).unwrap();
        Ok("ok".into())
    });
    s.feedback(comment(&id, "Aus restic")).unwrap();
    undo_file(&s, &id);
    is_undone.send(()).unwrap();
    wait(&s, &id);

    accept(&s, &id, NEW_NOTE);
    assert_eq!(read(&full), THIRD);
}

/// Undoing the batch and opening the note again offers everything, open or accepted before.
#[test]
fn undo_batch_offers_all() {
    for decision in [None, Some(Decision::Accepted)] {
        let (s, id, full) = open_answered();
        add_after(&s, &id);
        if let Some(decision) = decision {
            s.decide_file(&id, NEW_NOTE, decision).unwrap();
        }
        s.undo_batch(&id).unwrap();
        s.reopen(&id, NEW_NOTE).unwrap();
        accept(&s, &id, NEW_NOTE);
        assert_eq!(read(&full), THIRD, "{decision:?}");
    }
}
