use std::fs;

use hansei_andon::{Change, DRIFT, Docs, Finding, MISSING, UNKNOWN};
use hansei_config::ANDON_KEY;

use super::fake::{ANDON_TOKEN, SECRET_NOTE, complete, drift, missing, open_andon, unchanged};
use super::*;
use crate::FindingsView;

const KOMETA: &str = "docs.missing:regis/kometa";
const PLEX: &str = "docs.missing:regis/plex";

fn ids(fv: &FindingsView) -> Vec<&str> {
    let all = fv.report.findings.iter().map(|f| f.id.as_str());
    all.filter(|id| !id.is_empty()).collect()
}

fn findings(s: &Service) -> FindingsView {
    s.findings(Freshness::Fresh).unwrap()
}

fn is_fetching(s: &Service) -> bool {
    locked(&s.0.docs).is_fetching
}

#[test]
fn andon_findings() {
    let unknown_rule = Finding {
        id: "x".into(),
        rule: "docs.neu".into(),
        ..Finding::default()
    };
    let docs = complete(vec![
        missing("kometa"),
        missing("plex"),
        drift(NEXTCLOUD),
        drift(SECRET_NOTE),
        drift("IT/weg.md"),
        unknown_rule,
    ]);
    let b = open_andon(docs, unchanged);
    let s = &b.s;
    let before = s.home().unwrap().stats.conformity;

    let fv = findings(s);
    // Not listed: a note in a blocked folder, one that is gone, an unknown rule.
    let drifted = format!("docs.drift:{NEXTCLOUD}");
    assert_eq!(ids(&fv), [KOMETA, PLEX, drifted.as_str()]);
    let andon = fv.andon.as_ref().expect("andon");
    assert!(andon.complete && andon.error.is_empty(), "{andon:?}");
    assert_eq!(fv.report.conformity, before);
    let last = &fv.report.summary[fv.report.summary.len() - 2];
    assert!(
        last.rule == MISSING && last.count == 2 && last.paths.is_empty(),
        "summary {last:?}"
    );
    assert_eq!(fv.titles[MISSING], "Dienst ohne Notiz");

    // The next page view does not ask again. The first one may still be asking.
    eventually("still fetching", || !is_fetching(s));
    let calls = b.andon.calls();
    s.home().unwrap();
    assert!(
        !is_fetching(s) && b.andon.calls() == calls,
        "asked again right away"
    );
}

/// Only a complete answer says that a finding is fixed.
#[test]
fn andon_keeps_findings() {
    let docs = complete(vec![missing("kometa"), missing("plex")]);
    let b = open_andon(docs, unchanged);
    let s = &b.s;
    findings(s);

    b.andon.set(true, Docs::default());
    let fv = findings(s);
    let andon = fv.andon.clone().unwrap();
    assert!(
        ids(&fv).len() == 2 && andon.error.contains("502"),
        "down: {:?} {andon:?}",
        ids(&fv)
    );
    let partial = Docs {
        complete: false,
        findings: vec![missing("plex")],
    };
    b.andon.set(false, partial);
    let fv = findings(s);
    assert!(
        ids(&fv).len() == 2 && !fv.andon.as_ref().unwrap().complete,
        "incomplete: {:?}",
        ids(&fv)
    );
    b.andon.set(false, complete(vec![missing("plex")]));
    assert_eq!(ids(&findings(s)), [PLEX], "complete");

    s.0.options.keys.set(ANDON_KEY, "").unwrap();
    let error = findings(s).andon.unwrap().error;
    assert!(error.contains("hansei key set andon"), "no key: {error:?}");
}

/// A batch takes as many findings as it may have files and claims them; the next takes the
/// rest.
#[test]
fn andon_batch_claims() {
    let docs = complete(vec![missing("a"), missing("b"), missing("c")]);
    let b = open_andon(docs, |c, _, _| c.max_batch_files = 2);
    let s = &b.s;
    let wanted = [
        "- regis/a | https://git.example/a | a (a:1, 80:80)\n- regis/b",
        "- regis/c",
    ];
    for (i, want) in wanted.iter().enumerate() {
        let sum = s.finding_batch(MISSING, "").unwrap();
        wait(s, &sum.id);
        let prompt = locked(&b.prompts)[i].clone();
        assert!(prompt.contains(want), "prompt {i}: {prompt}");
    }
    let claimed = s.store().claims().open;
    assert_eq!(claimed.len(), 3, "{claimed:?}");
    assert!(
        s.finding_batch(MISSING, "").is_err(),
        "a batch without findings"
    );
    let err = s.finding_batch(UNKNOWN, "").expect_err("unknown stack");
    assert!(err.to_string().contains("Compose-Repo"), "{err}");
}

/// Frontmatter of a note for local models only does not reach another one.
#[test]
fn andon_local_only() {
    let b = open_andon(complete(vec![drift(NEXTCLOUD)]), |c, _, _| {
        c.local_only = owned(&["IT/Dienste"]);
    });
    let err = b.s.finding_batch(DRIFT, "").expect_err("sent");
    assert!(err.to_string().contains("nur lokal bearbeitet"), "{err}");
    assert!(locked(&b.prompts).is_empty());
}

/// Two pages load at once; neither may write into the other's list.
#[test]
fn andon_parallel() {
    let b = open_andon(complete(vec![missing("kometa")]), unchanged);
    let s = &b.s;
    findings(s);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let fv = s.findings(Freshness::Cached).unwrap();
                serde_json::to_vec(&fv).unwrap();
            });
        }
    });
}

/// The AI gets every difference in full, also when the row on the page is cut.
#[test]
fn andon_prompt_is_whole() {
    let mut d = drift(NEXTCLOUD);
    for i in 0..4 {
        d.changes.push(Change {
            field: "Image".into(),
            old: "alt".into(),
            new: format!("{}:{i}", "x".repeat(90)),
            from: "compose".into(),
        });
    }
    let b = open_andon(complete(vec![d]), unchanged);
    let sum = b.s.finding_batch(DRIFT, "").unwrap();
    wait(&b.s, &sum.id);
    let prompt = locked(&b.prompts)[0].clone();
    assert!(prompt.contains("x:3 (compose)"), "prompt is cut: {prompt}");
}

/// Without an answer there is a reason, not "nothing to do"; own rules do not ask Andon.
#[test]
fn andon_down_for_batch() {
    let b = open_andon(Docs::default(), unchanged);
    b.andon.set(true, Docs::default());
    let err = b.s.finding_batch(DRIFT, "").expect_err("down");
    assert!(err.to_string().contains("502"), "down: {err}");
    let calls = b.andon.calls();
    b.s.finding_batch("codename", "").unwrap();
    assert_eq!(b.andon.calls(), calls, "asked Andon for an own rule");
}

/// A new key counts at once, not after ten minutes.
#[test]
fn andon_new_key_asks_again() {
    let b = open_andon(complete(vec![missing("kometa")]), unchanged);
    let s = &b.s;
    s.0.options.keys.set(ANDON_KEY, "").unwrap();
    findings(s);
    s.set_key(ANDON_KEY, ANDON_TOKEN).unwrap();
    eventually("still without findings", || {
        ids(&s.findings(Freshness::Cached).unwrap()).len() == 1
    });
}

/// What an earlier batch had goes to the end, the oldest first: each finding gets its turn.
#[test]
fn andon_takes_turns() {
    let docs = complete(["a", "b", "c", "d", "e"].map(missing).to_vec());
    let b = open_andon(docs, |c, _, _| c.max_batch_files = 2);
    let s = &b.s;
    let mut got = Vec::new();
    for _ in 0..5 {
        let sum = s.finding_batch(MISSING, "").unwrap();
        wait(s, &sum.id);
        let claims = s.store().get(&sum.id).unwrap().claims.clone();
        let turn: String = claims
            .iter()
            .map(|id| id.trim_start_matches("docs.missing:regis/"))
            .collect();
        got.push(turn);
        s.discard(&sum.id).unwrap();
    }
    assert_eq!(got, ["ab", "cd", "ea", "bc", "da"]);
}

/// The nightly command is the only visitor: a note from today counts all the same.
#[test]
fn andon_sees_new_note() {
    const REL: &str = "IT/Dienste/Nebelhorn/Neu.md";
    let b = open_andon(complete(vec![drift(REL)]), unchanged);
    fs::write(b.s.path(REL), "# Neu\n").unwrap();
    b.s.finding_batch(DRIFT, "").unwrap();
}
