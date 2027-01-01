use std::fs;

use hansei_agent::Proposal;
use hansei_batch::{Author, Source, Status};
use serde_json::json;

use super::*;
use crate::Error;

#[test]
fn task_review_undo() {
    let s = open();
    let input = TaskInput {
        instruction: "Klartext-Secrets entfernen".into(),
        scope: owned(&["IT/Dienste"]),
        ..TaskInput::default()
    };
    let sum = s.task(input).unwrap();
    let b = wait(&s, &sum.id);
    assert_eq!(b.batch.status, Status::Review, "{:?}", b.batch);
    assert_eq!(b.batch.title, "Secrets entfernen");
    assert_eq!(b.batch.files.len(), 1);
    let id = b.batch.id;

    let fv = file_view(&s, &id, NEXTCLOUD);
    assert_eq!(fv.hunks.len(), 1, "{:?}", fv.hunks);
    assert_eq!(fv.hunks[0].reason, "Keine Klartext-Secrets");
    let shows_secret = fv
        .rows
        .iter()
        .flat_map(|r| r.old.iter().chain(&r.new))
        .any(|seg| seg.text.contains("Elbfeuer-2026!"));
    assert!(!shows_secret, "secret visible in the diff");

    let res = s
        .decide(&id, NEXTCLOUD, &fv.hunks[0].id, Decision::Accepted, "")
        .unwrap();
    assert!(res.written && res.done, "{res:?}");
    let raw = read(&s.path(NEXTCLOUD));
    assert!(raw.contains("siehe Vaultwarden: Nextcloud Admin"), "{raw}");
    let journal = s.journal(0).unwrap();
    assert!(journal.len() == 1 && journal[0].added == 1, "{journal:?}");

    s.undo_batch(&id).unwrap();
    assert!(read(&s.path(NEXTCLOUD)).contains("Elbfeuer-2026!"));
}

#[test]
fn feedback_revision() {
    let s = open();
    let b = wait(&s, &task(&s, "Secrets").id);
    let input = FeedbackInput {
        scope: hansei_batch::Scope::File,
        path: NEXTCLOUD.into(),
        ..comment(&b.batch.id, "Backup läuft über Borg, nicht Restic.")
    };
    s.feedback(input).unwrap();
    let b = wait(&s, &b.batch.id);

    assert_eq!(b.batch.files[0].versions, 2, "{:?}", b.batch.files);
    assert_eq!(b.thread.len(), 3, "{:?}", b.thread);
    assert_eq!(b.thread[1].text, "Erledigt.");
    assert_eq!(b.thread[2].role, Author::System);
    assert_eq!(b.thread[2].text, "v2 · Nextcloud.md: 2 Änderungen");
    let cmp = s.compare(&b.batch.id, NEXTCLOUD, 1, 2, SPLIT).unwrap();
    assert!(!cmp.rows.is_empty(), "{cmp:?}");
    assert_eq!(file_view(&s, &b.batch.id, NEXTCLOUD).hunks.len(), 2);
}

#[test]
fn stale_rebase_and_conflict() {
    let s = open();
    let b = wait(&s, &task(&s, "Secrets").id);
    let id = b.batch.id;

    // Someone edits the note elsewhere, far from the hunk: the change still fits.
    let full = s.path(NEXTCLOUD);
    let raw = read(&full).replacen("# Nextcloud", "# Nextcloud (Studio)", 1);
    fs::write(&full, raw).unwrap();
    let fv = file_view(&s, &id, NEXTCLOUD);
    assert!(fv.stale, "stale not detected");
    let res = s
        .decide(&id, NEXTCLOUD, &fv.hunks[0].id, Decision::Accepted, "")
        .unwrap();
    assert!(res.written, "rebase write: {res:?}");
    let raw = read(&full);
    assert!(
        raw.contains("(Studio)") && raw.contains("siehe Vaultwarden"),
        "{raw}"
    );
}

#[test]
fn codename_batch_without_ai() {
    let s = open();
    let sum = s.finding_batch("codename", "").unwrap();
    assert_eq!(sum.source, Source::Rules, "{sum:?}");
    assert_eq!(sum.files.len(), 2, "{sum:?}");
    let fv = file_view(&s, &sum.id, "IT/Geräte/Nebelhorn.md");
    assert_eq!(fv.hunks.len(), 1, "{fv:?}");
    assert!(fv.content.contains("Früher Nebelhorn"), "{fv:?}");
}

#[test]
fn findings_and_home() {
    let s = open();
    let f = s.findings(Freshness::Fresh).unwrap();
    assert_eq!(f.report.notes, 7, "{:?}", f.report.summary);
    assert_eq!(f.titles["secret"], "Klartext-Secrets");
    let h = s.home().unwrap();
    assert!(h.notes == 7 && !h.findings.is_empty(), "{h:?}");
}

#[test]
fn import_legacy_queue() {
    let mut vault = hansei_testvault::new();
    let queue = tempfile::tempdir().unwrap();
    let dir = queue.path().join("batch-a-secrets/IT/Dienste/Nebelhorn");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Nextcloud.md.proposed"), "# Nextcloud\n\nneu\n").unwrap();
    let review = r#"{"rel_path":"x","status":"pending","comments":[{"author":"user","text":"siehst du das?","timestamp":"2026-08-30T22:12:55Z"}]}"#;
    fs::write(dir.join("Nextcloud.md.review.json"), review).unwrap();
    vault.config.import_queue = queue.path().to_string_lossy().into_owned();
    let s = start(vault, Brain::new(script_model), |o| {
        o.providers = Box::new(crate::default_provider);
    });

    let list = s.batches().unwrap();
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].source, Source::Import);
    assert_eq!(list[0].files.len(), 1);
    let v = s.batch(&list[0].id).unwrap();
    assert!(
        v.thread.len() == 1 && v.thread[0].text == "siehst du das?",
        "{:?}",
        v.thread
    );
    assert_eq!(s.import().unwrap(), 0, "imported twice");
}

#[test]
fn second_process_is_busy() {
    let vault = hansei_testvault::new();
    let dir = tempfile::tempdir().unwrap();
    let s = Service::open(vault.config.clone(), options(dir.path())).unwrap();
    let second = Service::open(vault.config.clone(), options(dir.path()));
    let err = second.err();
    s.close();
    assert!(matches!(err, Some(Error::Busy)), "want Busy, got {err:?}");
}

/// A proposal that only differs in the final newline has no changes and must not block the
/// batch.
#[test]
fn noop_proposal_does_not_block() {
    const RESTORE: &str = "IT/Anleitungen/Restore.md";
    let s = open();
    let sum = s.finding_batch("codename", "").unwrap();
    let raw = read(&s.path(RESTORE));
    let mut store = s.store();
    let batch = store.get_mut(&sum.id).unwrap();
    let proposal = Proposal {
        path: RESTORE.into(),
        content: raw.strip_suffix('\n').unwrap_or(&raw).into(),
        summary: String::new(),
        changes: Vec::new(),
        base: raw.clone(),
        exists: true,
    };
    s.add_proposals(batch, vec![proposal], Author::Ai, "");
    assert!(
        batch.file(RESTORE).is_none(),
        "a proposal without changes was added"
    );
}

#[test]
fn find_only() {
    let s = open_with(Brain::new(|_, _, call| {
        let edit = json!({"path": NEXTCLOUD, "content": "neu", "summary": "neu"});
        let (answer, _) = call("propose_edit", edit);
        if !answer.contains("unknown tool") {
            return Err(LlmError::Provider(
                "find-only run offers propose_edit".into(),
            ));
        }
        call(
            "report_note",
            json!({"path": NEXTCLOUD, "reason": "Klartext-Passwort"}),
        );
        call(
            "finish",
            json!({"title": "Secrets suchen", "topic": "Secrets", "summary": "Eine Notiz."}),
        );
        Ok(String::new())
    }));
    let input = TaskInput {
        instruction: "Wo stehen Passwörter?".into(),
        find_only: true,
        ..TaskInput::default()
    };
    let sum = s.task(input).unwrap();
    let b = wait(&s, &sum.id);

    assert_eq!(b.batch.status, Status::Review, "{:?}", b.batch);
    let found = b.batch.found.notes();
    assert!(found.len() == 1 && found[0].path == NEXTCLOUD, "{found:?}");
    assert!(b.batch.files.is_empty(), "{:?}", b.batch.files);
}

#[test]
fn journal_diff_and_rule_section() {
    let s = open();
    let sum = s.finding_batch("codename", "").unwrap();
    let fv = file_view(&s, &sum.id, &sum.files[0].path);
    s.decide(&sum.id, &fv.path, &fv.hunks[0].id, Decision::Accepted, "")
        .unwrap();
    let journal = s.journal(1).unwrap();
    let cmp = s.journal_diff(&journal[0].id).unwrap();
    assert!(!cmp.rows.is_empty(), "journal diff {cmp:?}");
    let sec = s.rule_section("Design.md › Konventionen").unwrap();
    assert_eq!(sec.file, "IT/Design.md", "{sec:?}");
    assert!(sec.text.contains("Leuchtturm-Namen"), "{sec:?}");
}

#[test]
fn folder_tree() {
    let s = open();
    let folders = s.settings().unwrap().folders;
    let paths: Vec<&str> = folders.iter().map(|f| f.path.as_str()).collect();
    for path in &paths {
        assert!(
            !path.starts_with("Tagebuch/"),
            "listed a folder inside a blocked folder: {path}"
        );
    }
    let joined = paths.join(",");
    assert!(
        joined.contains("IT/Dienste/Nebelhorn") && joined.contains("Tagebuch"),
        "tree = {joined}"
    );
}

/// While the AI revises a batch nothing in it can be decided, edited or sent again: the run
/// works on what was there when it began.
#[test]
fn running_batch_is_closed() {
    let s = open();
    let id = task(&s, "Secrets").id;
    wait(&s, &id);
    let hunk = file_view(&s, &id, NEXTCLOUD).hunks[0].id.clone();
    s.brain.swap(|cancel, _, _| {
        while !cancel.is_cancelled() {
            thread::sleep(POLL);
        }
        Err(LlmError::Cancelled)
    });
    s.feedback(comment(&id, "Borg")).unwrap();

    let is_closed = |error: crate::Error| matches!(error, crate::Error::Running);
    let decision = Decision::Accepted;
    let decided = s.decide(&id, NEXTCLOUD, &hunk, decision, "");
    assert!(is_closed(decided.unwrap_err()));
    assert!(is_closed(
        s.decide_file(&id, NEXTCLOUD, decision).unwrap_err()
    ));
    assert!(is_closed(s.edit_file(&id, NEXTCLOUD, "x").unwrap_err()));
    assert!(is_closed(s.set_version(&id, NEXTCLOUD, 1).unwrap_err()));
    assert!(is_closed(s.reopen(&id, NEXTCLOUD).expect_err("reopened")));
    assert!(is_closed(s.feedback(comment(&id, "Nochmal")).unwrap_err()));

    s.cancel(&id).unwrap();
    let view = wait(&s, &id);
    assert!(
        view.thread
            .last()
            .unwrap()
            .text
            .contains("context canceled")
    );
    // The same between your feedback and the start of its run.
    s.store().get_mut(&id).unwrap().revising = true;
    assert!(is_closed(s.reopen(&id, NEXTCLOUD).expect_err("reopened")));
    s.store().get_mut(&id).unwrap().revising = false;
    assert!(accept(&s, &id, NEXTCLOUD).written);
}

/// A task that comes while the service closes is refused: a late run would write into a
/// folder another process may own by then.
#[test]
fn closing_takes_no_task() {
    let s = open();
    s.brain.swap(|cancel, _, _| {
        while !cancel.is_cancelled() {
            thread::sleep(POLL);
        }
        thread::sleep(Duration::from_millis(200)); // closing waits for this run
        Err(LlmError::Cancelled)
    });
    let id = task(&s, "Secrets").id;
    let closing = s.service.clone();
    let closing = thread::spawn(move || closing.close());
    eventually("closing", || s.is_closed());

    let input = TaskInput {
        instruction: "Zu spät".into(),
        ..TaskInput::default()
    };
    assert!(matches!(s.task(input), Err(crate::Error::Closed)));
    let late = s.feedback(comment(&id, "Zu spät"));
    assert!(matches!(
        late,
        Err(crate::Error::Closed | crate::Error::Running)
    ));
    closing.join().unwrap();
    assert_eq!(s.batches().unwrap().len(), 1);
}

/// A run that panics ends its batch with an error instead of leaving it at work.
#[test]
fn panic_ends_the_batch() {
    let s = open();
    let id = task(&s, "Secrets").id;
    wait(&s, &id);
    s.brain.swap(|_, _, _| panic!("kaputt"));
    let failed = task(&s, "Noch eins").id;
    let view = wait(&s, &failed);
    assert_eq!(view.batch.status, Status::Failed);
    assert!(view.batch.error.contains("fehlgeschlagen"), "{view:?}");

    s.feedback(comment(&id, "Borg")).unwrap();
    let view = wait(&s, &id);
    assert_eq!(view.batch.status, Status::Review);
    assert!(view.batch.error.contains("fehlgeschlagen"), "{view:?}");
}

/// The provisional title is cut without a space before the "…".
#[test]
fn title_is_cut_clean() {
    let s = open();
    let long = format!("{} {}", "a".repeat(47), "b".repeat(9));
    assert_eq!(task(&s, &long).title, format!("{}…", "a".repeat(47)));
}

/// A finished batch is finished again after a revision that panicked.
#[test]
fn panic_leaves_a_finished_batch_done() {
    let s = open();
    let id = task(&s, "Secrets").id;
    wait(&s, &id);
    assert!(accept(&s, &id, NEXTCLOUD).done);
    s.brain.swap(|_, _, _| panic!("kaputt"));
    s.feedback(comment(&id, "Borg")).unwrap();
    assert_eq!(wait(&s, &id).batch.status, Status::Done);
}
