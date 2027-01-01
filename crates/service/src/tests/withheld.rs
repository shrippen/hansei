use std::fs;

use hansei_andon::MISSING;
use hansei_rules::Id;
use hansei_testvault::FILES;

use super::andonnew::NEW_NOTE;
use super::fake::{complete, missing, open_andon};
use super::*;

/// The dead link in Nextcloud.md.
const QUOTED: &str = "Borg Backup Server";
const ASKED: &str = "Läuft Restic noch nach Borg?";
const DIENSTE: &str = "IT/Dienste";
const NEBELHORN: &str = "IT/Dienste/Nebelhorn";
const REGIS: &str = "IT/Dienste/Regis";
const DEVICE: &str = "IT/Geräte/Nebelhorn.md";
const DESIGN: &str = "IT/Design.md";
const SECRET_LINE: &str = "Restic nach Borg, sagt Nextcloud.md";
const OWN: &str = "Bitte die Backups prüfen";
const BLOCKED_DIR: &str = "Tagebuch";

/// All the AI was sent.
type Log = Arc<Mutex<Vec<String>>>;
/// A change that bars a batch.
type Change = fn(&Fixture, &str);
/// A change of the vault or the settings.
type Restrict = fn(&Fixture);
/// A batch to take a rule from.
type Source = fn() -> (Fixture, Log, String);

/// Runs one case of a table on a thread of its name, so a failure says which.
fn case(name: &str, run: impl FnOnce() + Send) {
    thread::scope(|scope| {
        let thread = thread::Builder::new().name(name.into());
        let running = thread.spawn_scoped(scope, run).unwrap();
        if let Err(panic) = running.join() {
            std::panic::resume_unwind(panic);
        }
    });
}

fn note(path: &str) -> &'static str {
    let found = FILES.iter().find(|(name, _)| *name == path);
    found.unwrap().1
}

/// A service with an AI outside this machine that reads Nextcloud.md if it may and asks about
/// it.
fn open_cloud(local_only: &[&str]) -> (Fixture, Log) {
    let sent = Log::default();
    let log = Arc::clone(&sent);
    let brain = Brain::new(move |_, prompt, call| {
        locked(&log).push(format!("{}{}", prompt.system, prompt.prompt));
        let (out, _) = call("read_note", json!({"path": NEXTCLOUD}));
        if out.contains("# Nextcloud") {
            call("ask_user", json!({"question": ASKED}));
        }
        Ok("ok".into())
    });
    brain.leave_machine();
    let mut vault = hansei_testvault::new();
    use_script(&mut vault.config);
    vault.config.local_only = owned(local_only);
    (start(vault, brain, |_| {}), sent)
}

/// A task from findings quotes lines of a table, whose head is not part of it.
#[test]
fn finding_hides_a_column() {
    let (s, sent) = open_cloud(&[]);
    let table = "| Dienst | Passwort |\n|---|---|\n| Immich | geheim987 |\n";
    fs::write(s.path(NEXTCLOUD), format!("# Nextcloud\n\n{table}")).unwrap();

    let b = s.finding_batch(Id::Secret.as_str(), "").unwrap();
    wait(&s, &b.id);
    let got = locked(&sent)[0].clone();
    assert!(
        got.contains("| Immich |") && !got.contains("geheim987"),
        "sent: {got}"
    );
}

/// A task from findings quotes the notes: those for local models only stay out of it.
#[test]
fn finding_local_only() {
    let (s, sent) = open_cloud(&[DIENSTE]);
    let b = s.finding_batch(Id::DeadLink.as_str(), "").unwrap();
    wait(&s, &b.id);
    let got = locked(&sent)[0].clone();
    assert!(
        !got.contains(QUOTED) && got.contains("Gibt es nicht"),
        "sent: {got}"
    );

    let err = s
        .finding_batch(Id::Secret.as_str(), "")
        .expect_err("only withheld findings");
    assert!(err.to_string().contains("nur lokal bearbeitet"), "{err}");
    assert_eq!(locked(&sent).len(), 1, "runs");
}

/// Without a restriction the next round still gets the task and the conversation.
#[test]
fn feedback_context() {
    let (s, sent) = open_cloud(&[]);
    let b = s.finding_batch(Id::DeadLink.as_str(), "").unwrap();
    wait(&s, &b.id);
    s.feedback(comment(&b.id, "Ja")).unwrap();
    wait(&s, &b.id);
    let got = locked(&sent)[1].clone();
    assert!(got.contains(QUOTED) && got.contains(ASKED), "sent: {got}");
}

/// A service with an AI outside this machine. In its first round it reads the note, asks
/// about it and proposes a new note with its text; later it proposes that note again.
fn open_asking(read_first: &'static str) -> (Fixture, Log, String) {
    let (s, sent) = open_cloud(&[]);
    let log = Arc::clone(&sent);
    s.brain.swap(move |_, prompt, call| {
        let (out, _) = call("read_proposal", json!({"path": NEW_NOTE}));
        let runs = {
            let mut log = locked(&log);
            log.push(format!("{}{}{out}", prompt.system, prompt.prompt));
            log.len()
        };
        if runs > 1 {
            return Ok("ok".into());
        }
        call("read_note", json!({"path": read_first}));
        let text = format!("{SECRET_LINE}\n");
        call(
            "propose_edit",
            json!({"path": NEW_NOTE, "content": text, "summary": "neu"}),
        );
        call("ask_user", json!({"question": ASKED}));
        Ok("ok".into())
    });
    let input = TaskInput {
        instruction: OWN.into(),
        scope: owned(&["IT/Geräte", REGIS, NEBELHORN]),
        ..TaskInput::default()
    };
    let b = s.task(input).unwrap();
    wait(&s, &b.id);
    (s, sent, b.id)
}

/// Moves a note into the blocked folder, as you would in Obsidian.
fn move_away(s: &Fixture, path: &str) {
    let name = Path::new(path).file_name().unwrap();
    fs::rename(s.path(path), s.path(BLOCKED_DIR).join(name)).unwrap();
}

/// Checks that a batch takes no feedback, no request for a new proposal and no rule, that
/// nothing of it leaves this machine and that your message leaves no trace in the batch.
fn refuses(s: &Fixture, sent: &Log, id: &str) {
    let messages = s.store().get(id).unwrap().thread.len();
    let runs = locked(sent).len();
    let mut input = comment(id, "Weiter");
    input.remember = true;
    let results = [
        ("feedback", s.feedback(input).err()),
        ("regenerate", s.regenerate(id, NEW_NOTE, "").err()),
        ("rule", s.rule_batch(id, "Hostnamen klein").err()),
    ];
    for (name, err) in results {
        let text = err.map(|e| e.to_string()).unwrap_or_default();
        assert!(text.contains("neuen Auftrag"), "{name}: {text:?}");
    }
    let others: Vec<String> = s.store().all().iter().map(|b| b.id.clone()).collect();
    for other in others {
        wait(s, &other);
    }
    let after = locked(sent)[runs..].to_vec();
    assert!(after.is_empty(), "sent {after:?}");
    let store = s.store();
    let b = store.get(id).unwrap();
    assert!(
        b.thread.len() == messages && !b.revising,
        "the refused feedback is in the batch: {} messages, was {messages}",
        b.thread.len()
    );
}

/// Checks that a batch takes feedback and sends the AI all it knew before.
fn takes(s: &Fixture, sent: &Log, id: &str, known: &[&str]) {
    s.feedback(comment(id, "Weiter")).unwrap();
    wait(s, id);
    let got = locked(sent).last().cloned().unwrap();
    for text in known.iter().chain(&["Weiter"]) {
        assert!(got.contains(text), "{text:?} is missing: {got}");
    }
}

fn block(s: &Fixture, folders: &[&str]) {
    let patch = SettingsPatch {
        block: Some(owned(folders)),
        ..SettingsPatch::default()
    };
    patched(s, patch);
}

fn keep_local(s: &Fixture, folders: &[&str]) {
    let patch = SettingsPatch {
        local_only: Some(owned(folders)),
        ..SettingsPatch::default()
    };
    patched(s, patch);
}

/// Once a note the AI worked with is blocked, for local models only or gone, all it wrote may
/// quote that note. For a provider outside this machine the batch then takes no more
/// feedback.
#[test]
fn barred_feedback() {
    // NEW_NOTE stays allowed.
    const FOLDER: &[&str] = &[BLOCKED_DIR, NEBELHORN];
    let cases: [(&str, &str, Change); 7] = [
        ("local only", NEXTCLOUD, |s, _| keep_local(s, FOLDER)),
        ("blocked", NEXTCLOUD, |s, _| block(s, FOLDER)),
        ("rule note", DEVICE, |s, _| keep_local(s, &[DESIGN])),
        ("moved", NEXTCLOUD, |s, _| move_away(s, NEXTCLOUD)),
        ("folder of the new note", DEVICE, |s, _| {
            keep_local(s, &[REGIS]);
        }),
        ("written note moved", DEVICE, |s, id| {
            accept(s, id, NEW_NOTE);
            move_away(s, NEW_NOTE);
        }),
        ("unknown sources", DEVICE, |s, id| {
            s.store().get_mut(id).unwrap().sources = None;
        }),
    ];
    for (name, read_first, change) in cases {
        case(name, || {
            let (s, sent, id) = open_asking(read_first);
            change(&s, &id);
            refuses(&s, &sent, &id);
        });
    }
}

/// A restricted folder the AI got nothing from takes nothing away.
#[test]
fn unread_restriction() {
    let (s, sent, id) = open_asking(DEVICE);
    keep_local(&s, &[NEBELHORN]);
    takes(&s, &sent, &id, &[OWN, ASKED, SECRET_LINE]);
}

/// Taking back a new note leaves the batch open: Hansei removed it, nobody moved it.
#[test]
fn undone_takes_feedback() {
    let (s, sent, id) = open_asking(DEVICE);
    accept(&s, &id, NEW_NOTE);
    s.undo_batch(&id).unwrap();
    takes(&s, &sent, &id, &[OWN, ASKED, SECRET_LINE]);
}

/// A local model keeps working: nothing leaves this machine.
#[test]
fn local_takes_feedback() {
    let (s, sent, id) = open_asking(NEXTCLOUD);
    s.brain.stay_home();
    locked(&s.0.providers).clear();
    keep_local(&s, &[NEBELHORN]);
    takes(&s, &sent, &id, &[OWN, ASKED, SECRET_LINE]);
}

/// An AI outside this machine that reads a note and proposes a new text for it.
fn proposing(s: &Fixture, sent: &Log, path: &'static str, content: String) {
    let log = Arc::clone(sent);
    s.brain.swap(move |_, prompt, call| {
        locked(&log).push(format!("{}{}", prompt.system, prompt.prompt));
        call("read_note", json!({"path": path}));
        call(
            "propose_edit",
            json!({"path": path, "content": content, "summary": "neu"}),
        );
        Ok("ok".into())
    });
}

/// A batch whose only file, a new text for Nextcloud.md, was rejected.
fn rejected_proposal(s: &Fixture, sent: &Log) -> String {
    let content = format!("{}\nMehr.\n", note(NEXTCLOUD));
    proposing(s, sent, NEXTCLOUD, content);
    let b = task(s, OWN);
    wait(s, &b.id);
    reject(s, &b.id, NEXTCLOUD);
    b.id
}

/// Looking at a file again does not make its moved note a new one.
#[test]
fn reopened_stays_barred() {
    let (s, sent) = open_cloud(&[]);
    let id = rejected_proposal(&s, &sent);
    move_away(&s, NEXTCLOUD);
    let _ = s.reopen(&id, NEXTCLOUD); // refused or not, the batch stays closed
    refuses(&s, &sent, &id);
}

/// A note you made at the place of a rejected new one: looking at the file again or writing
/// it brings your text into the batch, so your note counts from then on.
#[test]
fn your_note_counts() {
    const YOURS: &str = "Nur für mich\n";
    let cases: [(&str, Change); 2] = [
        ("looked at again", |s, id| {
            reject(s, id, NEW_NOTE);
            s.0.vault.write(NEW_NOTE, YOURS).unwrap();
            s.reopen(id, NEW_NOTE).unwrap();
        }),
        ("written and taken back", |s, id| {
            s.0.vault.write(NEW_NOTE, YOURS).unwrap();
            accept(s, id, NEW_NOTE);
            s.undo_file(id, NEW_NOTE).unwrap();
        }),
    ];
    for (name, change) in cases {
        case(name, || {
            let (s, sent, id) = open_asking(DEVICE);
            change(&s, &id);
            move_away(&s, NEW_NOTE);
            refuses(&s, &sent, &id);
        });
    }
}

/// The proposal of a file and the text it is based on.
fn texts(s: &Service, id: &str) -> (String, String) {
    let store = s.store();
    let file = store.get(id).unwrap().file(NEXTCLOUD).unwrap();
    (file.content().to_owned(), file.base.clone())
}

/// Looking at a file again carries the proposal over to your note: your text is in the batch
/// from then on. If the proposal no longer fits, nothing of your note gets in and nothing
/// changes.
#[test]
fn reopen_brings_your_text() {
    const YOURS: &str = "Nur für mich";
    const LINE: &str = "\nMehr.\n";
    let open = |text: String| {
        let (s, sent) = open_cloud(&[]);
        let id = rejected_proposal(&s, &sent);
        s.0.vault.write(NEXTCLOUD, &text).unwrap();
        let result = s.reopen(&id, NEXTCLOUD);
        (s, sent, id, result)
    };

    let (s, sent, id, result) = open(format!("{YOURS}\n\n{}", note(NEXTCLOUD)));
    result.unwrap();
    let (proposal, _) = texts(&s, &id);
    assert!(
        proposal.contains(YOURS) && proposal.contains(LINE),
        "proposal {proposal:?}"
    );
    takes(&s, &sent, &id, &[YOURS]);
    move_away(&s, NEXTCLOUD);
    refuses(&s, &sent, &id);

    let (s, _, id, result) = open(format!("{YOURS}\n"));
    let (proposal, base) = texts(&s, &id);
    assert!(
        result.is_err() && !format!("{proposal}{base}").contains(YOURS),
        "your text is in the batch, {result:?}"
    );
}

/// A rule may quote a new note of its batch before that is written. The rule's batch takes
/// feedback once the note is there, and closes with it.
#[test]
fn rule_from_draft() {
    let cases: [(&str, Restrict); 2] = [
        ("local only", |s| keep_local(s, &[REGIS])),
        ("moved", |s| move_away(s, NEW_NOTE)),
    ];
    for (name, change) in cases {
        case(name, || {
            let (s, sent, id) = open_asking(DEVICE);
            let rule = s.rule_batch(&id, &format!("„{ASKED}“: Ja")).unwrap();
            wait(&s, &rule.id);
            accept(&s, &id, NEW_NOTE);
            takes(&s, &sent, &rule.id, &[ASKED]);
            change(&s);
            refuses(&s, &sent, &rule.id);
        });
    }
}

/// Rules without the AI: the notes of the batch still count, the next round sends them.
#[test]
fn codename_barred() {
    let (s, sent) = open_cloud(&[]);
    let b = s.finding_batch(Id::Codename.as_str(), "").unwrap();
    move_away(&s, NEXTCLOUD);
    refuses(&s, &sent, &b.id);
}

/// A rule to remember may quote the AI's question. Its batch closes with the notes behind
/// that question: those the AI read and those the batch sent it.
#[test]
fn rule_barred() {
    let answer = format!("„{ASKED}“: Ja, täglich");
    let from: [(&str, Source); 2] = [
        ("read", || open_asking(NEXTCLOUD)),
        ("code names", || {
            let (s, sent) = open_cloud(&[]);
            let b = s.finding_batch(Id::Codename.as_str(), "").unwrap();
            (s, sent, b.id)
        }),
    ];
    for (name, open) in from {
        case(name, || {
            let (s, sent, id) = open();
            let rule = s.rule_batch(&id, &answer).unwrap();
            wait(&s, &rule.id);
            move_away(&s, NEXTCLOUD);
            refuses(&s, &sent, &rule.id);
        });
    }
}

/// A note the AI saw as it was after writing counts for a rule taken from that round, too.
#[test]
fn rule_from_written() {
    let (s, sent, id) = open_asking(DEVICE);
    accept(&s, &id, NEW_NOTE);
    takes(&s, &sent, &id, &[]);
    let rule = s.rule_batch(&id, &format!("„{ASKED}“: Ja")).unwrap();
    wait(&s, &rule.id);
    move_away(&s, NEW_NOTE);
    refuses(&s, &sent, &rule.id);
}

/// The template of a new note is part of the task; its folder can be restricted later, too.
#[test]
fn template_barred() {
    let docs = complete(vec![missing("kometa")]);
    let beside = open_andon(docs, |c, _, _| c.andon.template = NEXTCLOUD.into());
    let (s, prompts) = (&beside.s, &beside.prompts);
    let b = s.finding_batch(MISSING, "").unwrap();
    wait(s, &b.id);
    let first = locked(prompts)[0].clone();
    assert!(first.contains(QUOTED), "sent {first}");
    keep_local(s, &[NEBELHORN]);
    refuses(s, prompts, &b.id);
}

/// Writes a proposal of the old review tool.
fn put_legacy(queue: &Path, path: &str, content: &str) {
    let file = queue
        .join("batch-a-geraete")
        .join(format!("{path}.proposed"));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, content).unwrap();
}

/// An imported batch takes feedback as long as all notes the old tool worked on may go out,
/// also those the import left out: its proposals may quote them. One that is not there may
/// have been moved before the import.
#[test]
fn import_feedback() {
    const PROPOSED: &str = "NAS im Studio, neu.";
    // Local only, another proposal, moved away before the import, takes feedback.
    let cases = [
        ("free", DIENSTE, "", false, true),
        ("local only", "IT/Geräte", "", false, false),
        (
            "blocked beside",
            DIENSTE,
            "Tagebuch/2026-09-20.md",
            false,
            false,
        ),
        ("unchanged there", DIENSTE, NEXTCLOUD, false, false),
        ("moved before", "IT/Kein", NEXTCLOUD, true, false),
    ];
    for (name, local_only, beside, is_moved, is_taken) in cases {
        case(name, || {
            let (s, sent) = open_cloud(&[local_only]);
            let queue = tempfile::tempdir().unwrap();
            put_legacy(queue.path(), DEVICE, &format!("{PROPOSED}\n"));
            if !beside.is_empty() {
                put_legacy(queue.path(), beside, note(beside));
            }
            if is_moved {
                move_away(&s, beside);
            }
            let mut config = Config::clone(&s.config());
            config.import_queue = queue.path().to_string_lossy().into_owned();
            s.replace_config(config);
            assert_eq!(s.import().unwrap(), 1);
            let id = s.store().all()[0].id.clone();
            if is_taken {
                takes(&s, &sent, &id, &[PROPOSED]);
                return;
            }
            refuses(&s, &sent, &id);
        });
    }
}
