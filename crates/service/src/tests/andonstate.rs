use std::fmt::Write as _;
use std::fs;
use std::sync::mpsc;

use hansei_andon::{Docs, MISSING};
use hansei_config::{ANDON_HOOK_KEY, ANDON_KEY};
use hansei_secrets::{Error as KeyError, Keys};
use serde_json::Value;

use super::fake::{ANDON_TOKEN, Andon, Beside, HOOK_PATH, complete, missing, open_andon};
use super::*;

const KOMETA: &str = "docs.missing:regis/kometa";

/// Opens a service that sends its state to the fake Andon.
fn open_hook(docs: Docs) -> Beside {
    open_andon(docs, |_, andon, keys| {
        keys.set(ANDON_HOOK_KEY, &andon.hook()).unwrap();
    })
}

/// None without the list: Andon keeps the last one then.
fn claimed(state: &Value) -> Option<Vec<&str>> {
    let list = state["claimed"].as_array()?;
    Some(list.iter().filter_map(Value::as_str).collect())
}

fn wait_claimed(andon: &Andon, want: &[&str]) {
    andon.until(&format!("claiming {want:?}"), |s| {
        claimed(s).as_deref() == Some(want)
    });
}

fn wait_review(andon: &Andon, want: u64) {
    andon.until(&format!("with review {want}"), |s| s["review"] == want);
}

/// Waits for the error of the last sending; empty: none.
fn until_error(s: &Service, want: &str) {
    let mut got = String::new();
    let deadline = Instant::now() + PATIENCE;
    loop {
        got.clone_from(&locked(&s.0.docs).send_error);
        assert!(
            !got.contains("geheime-signatur"),
            "the address shows: {got}"
        );
        if got == want || !want.is_empty() && got.contains(want) {
            return;
        }
        assert!(Instant::now() < deadline, "error {got:?}, want {want:?}");
        thread::sleep(POLL);
    }
}

fn codename_batch(s: &Service) -> String {
    let sum = s.finding_batch("codename", "").unwrap();
    wait(s, &sum.id);
    sum.id
}

#[test]
fn state_reaches_andon() {
    let b = open_hook(complete(vec![missing("kometa")]));
    let (s, andon) = (&b.s, &b.andon);
    andon.until("without claims, not all conform", |state| {
        let conformity = state["conformity"].as_f64();
        claimed(state).is_some_and(|c| c.is_empty()) && conformity.is_some_and(|c| c < 1.0)
    });

    // An open batch claims its finding.
    let sum = s.finding_batch(MISSING, "").unwrap();
    wait(s, &sum.id);
    wait_claimed(andon, &[KOMETA]);
    s.discard(&sum.id).unwrap();
    wait_claimed(andon, &[]);

    // Nothing new, nothing sent.
    let n = andon.count();
    s.wake_andon();
    thread::sleep(10 * SEND_DELAY);
    assert_eq!(andon.count(), n, "the same state was sent twice");
}

/// A state that did not arrive goes out with the next change; no message shows the address.
#[test]
fn state_retries() {
    let b = open_hook(complete(Vec::new()));
    let (s, andon) = (&b.s, &b.andon);
    wait_review(andon, 0);
    andon.set(true, complete(Vec::new()));
    let id = codename_batch(s);
    until_error(s, "Stand nicht an andon gesendet");

    andon.set(false, complete(Vec::new()));
    s.wake_andon();
    wait_review(andon, 1);
    until_error(s, "");

    locked(&andon.state).no_hook = true;
    s.discard(&id).unwrap();
    until_error(s, "hansei key set andon-webhook");
}

/// A command ends right after its change: closing sends it.
#[test]
fn close_sends_state() {
    let b = open_hook(complete(Vec::new()));
    let (s, andon) = (&b.s, &b.andon);
    wait_review(andon, 0);
    codename_batch(s);
    s.close();
    let last = locked(&andon.state).states.last().cloned().unwrap();
    assert_eq!(last["review"], 1, "last state {last}");
}

/// Every file and folder below a folder with its size and time.
fn files(root: &Path) -> String {
    let mut entries: Vec<_> = fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    let mut out = String::new();
    for path in entries {
        let info = fs::metadata(&path).unwrap();
        let time = info.modified().unwrap();
        let _ = writeln!(out, "{} {} {time:?}", path.display(), info.len());
        if info.is_dir() {
            out.push_str(&files(&path));
        }
    }
    out
}

/// Sending leaves the vault alone, and an address that is none is refused.
#[test]
fn state_needs_no_note() {
    let b = open_hook(complete(Vec::new()));
    let s = &b.s;
    let root = s.path("");
    let before = files(&root);
    codename_batch(s);
    wait_review(&b.andon, 1);
    assert_eq!(files(&root), before, "vault changed");
    assert!(
        s.set_key(ANDON_HOOK_KEY, "geheim").is_err(),
        "took an address without http"
    );
}

/// Knows Andon's token; reading anything else fails like on a machine without a keyring.
struct NoKeyring;

impl Keys for NoKeyring {
    fn get(&self, provider: &str) -> Result<String, KeyError> {
        if provider == ANDON_KEY {
            return Ok(ANDON_TOKEN.into());
        }
        let no_bus = keyring::Error::PlatformFailure("no dbus".into());
        Err(no_bus.into())
    }

    fn set(&self, _: &str, _: &str) -> Result<(), KeyError> {
        Ok(())
    }
}

/// Without a webhook there is nothing to report, also where no keyring runs (a server).
#[test]
fn no_hook_no_error() {
    let andon = Andon::new(complete(Vec::new()));
    let mut vault = hansei_testvault::new();
    use_script(&mut vault.config);
    vault.config.andon.url.clone_from(&andon.url);
    let s = start(vault, Brain::new(script_model), |o| {
        o.keys = Box::new(NoKeyring);
    });
    // The first answer wakes the sender, which finds no keyring.
    let fv = s.findings(Freshness::Fresh).unwrap();
    assert_eq!(fv.andon.unwrap().error, "");
    thread::sleep(10 * SEND_DELAY);
    let fv = s.findings(Freshness::Fresh).unwrap();
    assert_eq!(fv.andon.unwrap().error, "");
}

/// After a refusal the state goes out again, even if it is the one sent before.
#[test]
fn state_after_refusal() {
    let b = open_hook(complete(Vec::new()));
    let (s, andon) = (&b.s, &b.andon);
    wait_review(andon, 0);
    locked(&andon.state).no_hook = true;
    let sum = s.finding_batch("codename", "").unwrap();
    until_error(s, "hansei key set andon-webhook");
    let err = s.finding_batch(MISSING, "").expect_err("no findings");
    assert!(
        err.to_string().contains("no findings"),
        "a sending error as reason: {err}"
    );

    locked(&andon.state).no_hook = false;
    s.discard(&sum.id).unwrap();
    until_error(s, "");
}

/// Another address knows nothing yet and gets the state, though it did not change.
#[test]
fn new_hook_gets_state() {
    let b = open_hook(complete(Vec::new()));
    let s = &b.s;
    wait_review(&b.andon, 0);
    let other = Andon::new(Docs::default());
    assert!(other.hook().ends_with(HOOK_PATH));
    s.set_key(ANDON_HOOK_KEY, &other.hook()).unwrap();
    wait_review(&other, 0);
}

/// Closing breaks off a run; Andon learns that nobody works on its finding any more.
#[test]
fn close_during_run() {
    let b = open_hook(complete(vec![missing("kometa")]));
    let (s, andon) = (&b.s, &b.andon);
    let (running, started) = mpsc::channel();
    s.brain.swap(move |cancel, _, _| {
        let _ = running.send(());
        while !cancel.is_cancelled() {
            thread::sleep(POLL);
        }
        Err(LlmError::Cancelled)
    });
    s.finding_batch(MISSING, "").unwrap();
    started.recv_timeout(PATIENCE).unwrap();
    wait_claimed(andon, &[KOMETA]);
    s.close();
    wait_claimed(andon, &[]);
}
