use std::sync::{Arc, Mutex};

use hansei_batch::{Batch, File, FileStatus, Message, Version};
use hansei_config::Config;
use hansei_llm::{Cancel, Provider, Script};
use hansei_testvault::TestVault;
use hansei_vault::Vault;
use jiff::Zoned;
use serde_json::json;

use crate::run::{Goal, Run};
use crate::{Env, Outcome, create, revise, specs};

fn open(setup: impl Fn(&mut Config)) -> (TestVault, Vault) {
    let mut test = hansei_testvault::new();
    setup(&mut test.config);
    let vault = Vault::open(&test.config).unwrap();
    vault.scan();
    (test, vault)
}

fn with_env<T>(
    test: &TestVault,
    vault: &Vault,
    provider: &dyn Provider,
    act: impl FnOnce(&Env) -> T,
) -> T {
    act(&Env {
        vault,
        config: &test.config,
        provider,
        lang: "de",
        now: Zoned::now(),
        cancel: &Cancel::default(),
        on_event: &|_| {},
    })
}

/// A model that asks a question and remembers what it was told.
fn listening() -> (Script, Arc<Mutex<String>>) {
    let seen = Arc::new(Mutex::new(String::new()));
    let told = Arc::clone(&seen);
    let script = Script::new("s", move |_, prompt, call| {
        call(specs::ASK_USER, json!({"question": "?"}));
        *told.lock().unwrap() = format!("{}{}", prompt.prompt, prompt.system);
        Ok(String::new())
    });
    (script, seen)
}

fn silent() -> Script {
    Script::new("s", |_, _, _| Ok(String::new()))
}

/// A secret typed into the task must not reach the model.
#[test]
fn the_task_is_redacted() {
    let (test, vault) = open(|_| {});
    let (script, seen) = listening();
    let out = with_env(&test, &vault, &script, |env| {
        create(env, "Setze Passwort: Geheim-12345 überall ein", &[])
    });
    assert!(out.error.is_none(), "{:?}", out.error);
    let seen = seen.lock().unwrap();
    assert!(seen.contains("Setze Passwort") && !seen.contains("Geheim-12345"));
}

/// Notes in folders for local models only stay away from other providers.
#[test]
fn local_notes_stay_here() {
    let (test, vault) = open(|c| c.local_only = vec!["IT/Anleitungen".into()]);
    with_env(&test, &vault, &silent().external(), |env| {
        let mut run = Run::new(env, &[], Goal::Propose);
        assert!(run.read_note("IT/Anleitungen/Restore.md").is_err());
        run.read_note("IT/Geräte/Nebelhorn.md").unwrap();
        // No hit says that something was left out, but not whether it matched.
        for word in ["Restore", "gibtesnicht"] {
            let out = run.search(word, "");
            assert!(out.contains("were not searched"), "{word}: {out}");
        }
    });
}

/// A hit is one line, but a private key shows only as a whole.
#[test]
fn search_hides_a_key() {
    let (test, vault) = open(|_| {});
    let note =
        "# Zugang\n-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\n-----END RSA PRIVATE KEY-----\n";
    vault.write("IT/Geräte/Key.md", note).unwrap();
    with_env(&test, &vault, &silent().external(), |env| {
        let mut run = Run::new(env, &[], Goal::Propose);
        let out = run.search("key.md", "");
        assert!(out.contains("Key.md:1: # Zugang"), "{out}");
        assert!(!out.contains("MIIEabc"), "{out}");
    });
}

/// Notes too large to show in full must not be edited: the model would drop the missing tail.
#[test]
fn a_huge_note_is_not_editable() {
    let (test, vault) = open(|_| {});
    vault
        .write("IT/Groß.md", &"Zeile mit Text\n".repeat(20_000))
        .unwrap();
    with_env(&test, &vault, &silent(), |env| {
        let mut run = Run::new(env, &[], Goal::Propose);
        assert!(
            run.read_note("IT/Groß.md")
                .unwrap_err()
                .contains("too large")
        );
    });
}

/// A folder set to local models only, or blocked, after the batch was made: its text stays
/// here and the rest of the batch can still be revised.
#[test]
fn a_revision_leaves_withheld_notes_out() {
    const FOLDER: &str = "IT/Anleitungen";
    let local = |c: &mut Config| c.local_only = vec![FOLDER.into()];
    let blocked = |c: &mut Config| c.block.push(FOLDER.into());
    for status in [FileStatus::Open, FileStatus::Applied] {
        revise_withheld(status, local);
        revise_withheld(status, blocked);
    }
}

fn revise_withheld(status: FileStatus, setup: impl Fn(&mut Config)) {
    const REL: &str = "IT/Anleitungen/Restore.md";
    let (test, vault) = open(setup);
    let seen = Arc::new(Mutex::new(String::new()));
    let told = Arc::clone(&seen);
    let script = Script::new("ext", move |_, prompt, call| {
        let (proposal, _) = call(specs::READ_PROPOSAL, json!({"path": REL}));
        *told.lock().unwrap() = format!("{}{proposal}", prompt.prompt);
        Ok("ok".to_owned())
    });
    let mut file = File::new(REL, "alt", true);
    file.status = status;
    file.add_version(Version {
        content: "privater Text".into(),
        ..Version::default()
    });
    let batch = Batch {
        files: vec![file],
        ..Batch::default()
    };
    let feedback = Message {
        text: "kürzer".into(),
        ..Message::default()
    };
    let out = with_env(&test, &vault, &script.external(), |env| {
        revise(env, &batch, &feedback)
    });
    assert!(out.error.is_none(), "{status:?}: {:?}", out.error);
    let seen = seen.lock().unwrap();
    assert!(
        !seen.contains("privater Text") && seen.contains(REL),
        "{seen}"
    );
}

/// A rule note for local models only does not go to another provider.
#[test]
fn the_rulebook_respects_local_only() {
    const RULE: &str = "Leuchtturm-Namen";
    let (test, vault) = open(|c| c.local_only = vec!["IT/Design.md".into()]);
    for is_local in [true, false] {
        let (script, seen) = listening();
        let script = if is_local { script } else { script.external() };
        let out = with_env(&test, &vault, &script, |env| create(env, "x", &[]));
        assert!(out.error.is_none());
        let seen = seen.lock().unwrap();
        assert_eq!(seen.contains(RULE), is_local, "{seen}");
        assert!(seen.contains("agent.md"));
    }
}

/// Runs a model that calls tools one after the other and returns what each answered.
fn play(calls: Vec<(&'static str, serde_json::Value)>) -> (Outcome, Vec<(String, bool)>) {
    let (test, vault) = open(|c| c.max_batch_files = 1);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&answers);
    let script = Script::new("s", move |_, _, call| {
        for (name, input) in &calls {
            heard.lock().unwrap().push(call(name, input.clone()));
        }
        Ok(" done ".to_owned())
    });
    let out = with_env(&test, &vault, &script, |env| create(env, "x", &[]));
    let answers = answers.lock().unwrap().clone();
    (out, answers)
}

#[test]
fn proposes_what_it_read() {
    const NOTE: &str = "IT/Geräte/Nebelhorn.md";
    let edit = |path: &str, content: &str| json!({"path": path, "content": content, "summary": "s", "changes": null});
    let (out, answers) = play(vec![
        (specs::PROPOSE_EDIT, edit(NOTE, "neu")),
        (specs::READ_NOTE, json!({"path": format!(" {NOTE} ")})),
        (specs::PROPOSE_EDIT, edit(NOTE, "⟦GEHEIM_99⟧")),
        (specs::PROPOSE_EDIT, edit(NOTE, "eins\n")),
        (specs::PROPOSE_EDIT, edit(NOTE, "zwei\n")),
        (specs::PROPOSE_EDIT, edit("IT/Neu.md", "zu viel\n")),
        (specs::PROPOSE_EDIT, edit("../x.md", "raus\n")),
        (specs::READ_NOTE, json!({"path": "Tagebuch/2026-09-20.md"})),
        (
            specs::FINISH,
            json!({"title": " T ", "topic": "x", "summary": "y"}),
        ),
    ]);
    let failed: Vec<bool> = answers.iter().map(|(_, is_error)| *is_error).collect();
    assert_eq!(
        failed,
        [true, false, true, false, false, true, true, true, false],
        "{answers:?}"
    );
    assert!(out.error.is_none());
    assert_eq!((out.title.as_str(), out.reply.as_str()), ("T", "done"));
    assert_eq!(out.proposals.len(), 1);
    assert_eq!(out.proposals[0].content, "zwei\n");
    assert!(out.proposals[0].exists && !out.proposals[0].base.is_empty());
    assert!(out.sources.iter().any(|s| s == NOTE));
}

#[test]
fn a_run_without_result_is_an_error() {
    let (out, _) = play(vec![(specs::LIST_NOTES, json!({}))]);
    assert!(matches!(out.error, Some(crate::Error::Nothing)));
}

/// A name keeps its combining characters in the prompt, so the model can ask for the note.
#[test]
fn a_prompt_names_notes_as_they_are() {
    const NOTE: &str = "IT/⚠\u{fe0f} Gera\u{308}te.md";
    let (test, vault) = open(|_| {});
    let (script, seen) = listening();
    let mut file = File::new(NOTE, "alte Gera\u{308}te \"A\"\n", false);
    file.add_version(Version {
        content: "neue Gera\u{308}te \"B\"\n".into(),
        ..Version::default()
    });
    let hunk = file.diff().hunks[0].id.clone();
    file.decisions
        .insert(hunk, hansei_batch::Decision::Accepted);
    let batch = Batch {
        files: vec![file],
        ..Batch::default()
    };
    let out = with_env(&test, &vault, &script, |env| {
        revise(env, &batch, &Message::default())
    });
    assert!(out.error.is_none(), "{:?}", out.error);
    let seen = seen.lock().unwrap();
    assert!(seen.contains(&format!("path=\"{NOTE}\"")), "{seen}");
    let change = "\"alte Gera\u{308}te \\\"A\\\"\" → \"neue Gera\u{308}te \\\"B\\\"\"";
    assert!(seen.contains(change), "{seen}");
}

/// Your decisions quote single lines: hidden as part of the note, with its placeholders.
#[test]
fn decisions_hide_secrets() {
    let key =
        |body: &str| format!("-----BEGIN PRIVATE KEY-----\n{body}\n-----END PRIVATE KEY-----\n");
    let note =
        |body: &str, token: &str| format!("Passwort: erstes11\n\n{}\nToken: {token}\n", key(body));
    let (test, vault) = open(|_| {});
    let (script, seen) = listening();
    let mut file = File::new("IT/Key.md", &note("MIIEone", "zweites22"), false);
    file.add_version(Version {
        content: note("MIIEnew", "drittes33"),
        ..Version::default()
    });
    for hunk in &file.diff().hunks {
        file.decide(&hunk.id, hansei_batch::Decision::Accepted);
    }
    let batch = Batch {
        files: vec![file],
        ..Batch::default()
    };
    with_env(&test, &vault, &script, |env| {
        revise(env, &batch, &Message::default())
    });
    let seen = seen.lock().unwrap();
    assert!(!seen.contains("MIIE"), "{seen}");
    // 1 to 3 are in the proposal: the password, the new key and the new token.
    assert!(
        seen.contains("\"Token: ⟦GEHEIM_5⟧\" → \"Token: ⟦GEHEIM_3⟧\""),
        "{seen}"
    );
}

/// A field that is null counts as missing, also inside of a change.
#[test]
fn null_is_missing() {
    const NOTE: &str = "IT/Geräte/Nebelhorn.md";
    let change = json!({"before": "a", "after": "b", "reason": "r", "rule": null});
    let edit = json!({"path": NOTE, "content": "neu\n", "summary": "s", "changes": [change]});
    let (out, answers) = play(vec![
        (specs::READ_NOTE, json!({"path": NOTE})),
        (specs::PROPOSE_EDIT, edit),
    ]);
    assert!(!answers[1].1, "{answers:?}");
    assert_eq!(out.proposals[0].changes[0].reason, "r");
}
