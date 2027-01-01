use std::fs;

use hansei_batch::{Author, Batch, File, Status, Version, new_id};
use hansei_diff::Hunk;

use super::*;
use crate::HunkView;
use crate::own::{OwnEdit, decide_own};

const OWN_NOTE: &str = "IT/Dienste/Eigenes.md";
const OWN_BASE: &str = "# A\neins\n\n# B\nzwei\n\n# C\ndrei\n";
const OWN_OFFER: &str = "# A\nEINS\n\n# B\nZWEI\n\n# C\nDREI\n";
const ROUNDS: usize = 20_000;

/// Puts a note in the vault and a batch with a proposal for it under review.
fn propose(base: &str, offer: &str) -> (Fixture, String, PathBuf) {
    let s = open();
    let full = s.path(OWN_NOTE);
    fs::write(&full, base).unwrap();
    let mut f = File::new(OWN_NOTE, base, true);
    f.add_version(Version {
        content: offer.into(),
        author: Author::Ai,
        ..Version::default()
    });
    let b = Batch {
        id: new_id(),
        title: "Eigenes".into(),
        status: Status::Review,
        files: vec![f],
        ..Batch::default()
    };
    let id = b.id.clone();
    s.store().put(b).unwrap();
    (s, id, full)
}

fn hunks(s: &Service, id: &str) -> Vec<HunkView> {
    s.file(id, OWN_NOTE, SPLIT, Secrets::Revealed)
        .unwrap()
        .hunks
}

/// Joins the state of every change, top to bottom.
fn states(s: &Service, id: &str) -> String {
    let all: Vec<&str> = hunks(s, id).iter().map(|h| h.state.as_str()).collect();
    all.join(" ")
}

/// Editing one change decides only that one: the others are neither accepted nor written.
#[test]
fn edit_decides_only_itself() {
    let (s, id, full) = propose(OWN_BASE, OWN_OFFER);
    let hs = hunks(&s, &id);
    s.decide(&id, OWN_NOTE, &hs[2].id, Decision::Rejected, "falsch")
        .unwrap();
    s.edit_hunk(&id, OWN_NOTE, &hs[0].id, "meins").unwrap();
    assert_eq!(states(&s, &id), "accepted pending rejected");
    assert_eq!(hunks(&s, &id)[2].rejected, "falsch");
    reject(&s, &id, OWN_NOTE);
    assert_eq!(read(&full), OWN_BASE.replacen("eins", "meins", 1));
}

/// Editing the whole proposal in your editor decides nothing: what is new stays open.
#[test]
fn edit_file_decides_nothing() {
    let zwei = OWN_OFFER.replacen("ZWEI", "meins", 1);
    let heading = OWN_OFFER.replacen("# C", "# Meins", 1);
    let top = format!("oben\n{OWN_OFFER}");
    let taken = OWN_OFFER.replacen("ZWEI", "zwei", 1);
    let next_to = OWN_OFFER.replacen("EINS\n", "EINS\nmeins\n", 1);
    let cases: &[(&str, &str, &str, &str)] = &[
        ("change", OWN_OFFER, &zwei, "pending pending pending"),
        (
            "far away",
            "# A\neins\n\n# B\nzwei\n\n# C\nDREI\n",
            "# A\nmeins\n\n# B\nzwei\n\n# C\nDREI\n",
            "pending pending",
        ),
        (
            "typo in an added line",
            "# A\neins\nleuft hier\n\n# B\nzwei\n\n# C\ndrei\n",
            "# A\neins\nläuft hier\n\n# B\nzwei\n\n# C\ndrei\n",
            "pending",
        ),
        (
            "around a deletion",
            "# A\neins\n\nzwei\n\n# C\ndrei\n",
            "# A\neins!\nzwei!\n\n# C\ndrei\n",
            "pending",
        ),
        (
            "partly back",
            "# A\nKURZ\n\n# C\ndrei\n",
            "# A\neins\n\n# C\ndrei\n",
            "pending",
        ),
        (
            "taken out, not back",
            "# A\nKURZ\n\n# C\ndrei\n",
            "# A\n\n# C\ndrei\n",
            "pending",
        ),
        ("elsewhere", OWN_OFFER, &heading, "pending pending pending"),
        (
            "new line",
            OWN_OFFER,
            &top,
            "pending pending pending pending",
        ),
        ("taken out", OWN_OFFER, &taken, "pending pending"),
        (
            "inside",
            "# A\nEINS\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n",
            "# A\nEINS\nmeins\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n",
            "pending",
        ),
        (
            "part of it",
            "# A\nEINS\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n",
            "# A\nmeins\nzusatz\n\n# B\nzwei\n\n# C\ndrei\n",
            "pending",
        ),
        (
            "falls apart",
            "# A\nX\nY\nZ\nzwei\n\n# C\ndrei\n",
            "# A\nX\n\nZ\nzwei\n\n# C\ndrei\n",
            "pending pending",
        ),
        ("next to it", OWN_OFFER, &next_to, "pending pending pending"),
    ];
    for &(name, offer, text, want) in cases {
        let (s, id, _) = propose(OWN_BASE, offer);
        s.edit_file(&id, OWN_NOTE, text).unwrap();
        assert_eq!(states(&s, &id), want, "{name}");
    }
}

/// Two equal changes: the number in the ID moves up when the first one is edited, and the
/// decision on the first must not land on the second.
#[test]
fn edit_keeps_equal_changes_apart() {
    let (s, id, _) = propose("x\neins\ny\nx\neins\ny\n", "x\nEINS\ny\nx\nEINS\ny\n");
    let first = hunks(&s, &id)[0].id.clone();
    s.decide(&id, OWN_NOTE, &first, Decision::Accepted, "")
        .unwrap();
    s.edit_hunk(&id, OWN_NOTE, &first, "meins").unwrap();
    assert_eq!(states(&s, &id), "accepted pending");
}

/// What you wrote into the note since stays: reviewing again proposes only the AI's changes.
#[test]
fn reopen_keeps_your_text() {
    let (s, id, full) = propose(OWN_BASE, OWN_OFFER);
    let first = hunks(&s, &id)[0].id.clone();
    s.decide(&id, OWN_NOTE, &first, Decision::Rejected, "falsch")
        .unwrap();
    reject(&s, &id, OWN_NOTE);
    fs::write(&full, format!("Einleitung\n\n{OWN_BASE}\nvon mir\n")).unwrap();
    s.reopen(&id, OWN_NOTE).unwrap();
    accept(&s, &id, OWN_NOTE);
    assert_eq!(
        hunks(&s, &id)[0].rejected,
        "",
        "accepted, but still rejected"
    );
    assert_eq!(read(&full), format!("Einleitung\n\n{OWN_OFFER}\nvon mir\n"));
}

/// A change that no longer fits is said, not turned into a proposal against your text.
#[test]
fn reopen_conflict() {
    let (s, id, full) = propose(OWN_BASE, OWN_OFFER);
    reject(&s, &id, OWN_NOTE);
    fs::write(&full, "# Ganz anders\n").unwrap();
    let err = s.reopen(&id, OWN_NOTE).expect_err("opened");
    assert!(
        err.to_string().contains("neuen Auftrag"),
        "no way on: {err}"
    );
    assert_eq!(status(&s, &id).0, FileStatus::Skipped);
}

/// A small random generator with a fixed start, so a failure repeats.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit as u64).unwrap()
    }

    /// Up to `most` lines out of a, b and c.
    fn text(&mut self, most: usize) -> String {
        let count = self.below(most + 1);
        (0..count)
            .map(|_| ["a\n", "b\n", "c\n"][self.below(3)])
            .collect()
    }
}

/// Whatever the texts look like: what counts as accepted after an edit is your text for that
/// change and nothing else, or nothing at all. Few different lines make the diff realign.
#[test]
fn edit_accepts_nothing_else() {
    let mut random = Random(1);
    for _ in 0..ROUNDS {
        let (base, offer, own) = (random.text(9), random.text(9), random.text(3));
        let mut f = File::new("a.md", &base, false);
        f.add_version(Version {
            content: offer.clone(),
            ..Version::default()
        });
        let before = f.diff();
        if before.hunks.is_empty() {
            continue;
        }
        let target = before.hunks[random.below(before.hunks.len())].clone();
        let lines: Vec<String> = own.lines().map(str::to_owned).collect();
        let with = |others: fn(&Hunk) -> Vec<String>| {
            before.apply_with(|h| {
                if h.id == target.id {
                    return lines.clone();
                }
                others(h)
            })
        };

        f.add_version(Version {
            content: with(|h| h.new_lines.clone()),
            ..Version::default()
        });
        let edit = OwnEdit {
            hunk: target.clone(),
            lines: lines.len(),
        };
        decide_own(&mut f, &before, Some(&edit));
        let got = f.diff().apply(|h| f.decision(&h.id) == Decision::Accepted);
        let want = with(|h| h.old_lines.clone());
        assert!(
            got == want || got == base,
            "base {base:?}, offer {offer:?}, own {own:?}: accepted {got:?}, want {want:?}"
        );
    }
}

/// A decision made before the edit stays with its change.
#[test]
fn edit_file_keeps_decisions() {
    let (s, id, full) = propose(OWN_BASE, OWN_OFFER);
    let hs = hunks(&s, &id);
    for (hunk, decision) in hs.iter().zip([Decision::Accepted, Decision::Rejected]) {
        s.decide(&id, OWN_NOTE, &hunk.id, decision, "").unwrap();
    }
    let text = format!("oben\n{}", OWN_OFFER.replacen("DREI", "meins", 1));
    s.edit_file(&id, OWN_NOTE, &text).unwrap();
    assert_eq!(states(&s, &id), "pending accepted rejected pending");
    reject(&s, &id, OWN_NOTE);
    assert_eq!(read(&full), OWN_BASE.replacen("eins", "EINS", 1));
}
