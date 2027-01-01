use hansei_batch::{Author, Batch, File, Status, Version, new_id};
use hansei_diff::{Row, RowKind};

use super::*;
use crate::HunkView;
use crate::flow::{first_file, first_hunk, folds, next_file, next_hunk};

const LINES: usize = 12;

/// Has four changes in lines 2, 5, 8 and 11 of twelve.
fn flow_file() -> File {
    let old: Vec<String> = (1..=LINES).map(|i| format!("Zeile {i}")).collect();
    let mut new = old.clone();
    for at in (1..LINES).step_by(3) {
        new[at].push_str(" neu");
    }
    let mut f = File::new("a.md", &format!("{}\n", old.join("\n")), true);
    f.add_version(Version {
        content: format!("{}\n", new.join("\n")),
        ..Version::default()
    });
    f
}

#[test]
fn next_hunk_wraps() {
    let mut f = flow_file();
    let hunks = f.diff().hunks.clone();
    assert_eq!(hunks.len(), 4);
    f.decide(&hunks[1].id, Decision::Accepted);
    f.decide(&hunks[2].id, Decision::Rejected);
    assert_eq!(first_hunk(&f), 0, "from the top");
    for (after, want) in [(0, 3), (1, 3), (2, 3), (3, 0)] {
        assert_eq!(next_hunk(&f, after), want, "after {after}");
    }
    f.decide(&hunks[0].id, Decision::Accepted);
    f.decide(&hunks[3].id, Decision::Accepted);
    assert_eq!(next_hunk(&f, 2), 2, "none left: stay");
}

#[test]
fn next_file_skips_decided() {
    let file = |path: &str, status| {
        let mut f = File::new(path, "", false);
        f.status = status;
        f
    };
    let mut b = Batch {
        files: vec![
            file("a.md", FileStatus::Applied),
            file("b.md", FileStatus::Open),
            file("c.md", FileStatus::Open),
        ],
        ..Batch::default()
    };
    assert_eq!(first_file(&b), "b.md");
    assert_eq!(next_file(&b, "b.md"), "c.md");
    assert_eq!(next_file(&b, "c.md"), "b.md");
    b.files[1].status = FileStatus::Skipped;
    b.files[2].status = FileStatus::Undone;
    let both = format!("{}|{}", first_file(&b), next_file(&b, "c.md"));
    assert_eq!(both, "a.md|", "nothing open");
    assert_eq!(first_file(&Batch::default()), "", "no file");
}

/// Draws the rows left when the given changes are folded: H a header, . a line of a change,
/// - context.
fn shown(rows: &[Row], folds: &[Vec<usize>], folded: &[usize]) -> String {
    let mut out = String::new();
    for (row, fold) in rows.iter().zip(folds) {
        if !fold.is_empty() && fold.iter().all(|h| folded.contains(h)) {
            continue;
        }
        out.push(match row.kind {
            RowKind::Hunk => 'H',
            _ if row.hunk >= 0 => '.',
            _ => '-',
        });
    }
    out
}

fn hunk_states(states: [Decision; 4]) -> Vec<HunkView> {
    let view = |state| HunkView {
        id: String::new(),
        index: 0,
        heading: String::new(),
        state,
        reason: String::new(),
        rule: String::new(),
        rejected: String::new(),
        old_start: 0,
        old_count: 0,
        new_start: 0,
        new_count: 0,
        feedback: 0,
        folded: false,
    };
    states.into_iter().map(view).collect()
}

#[test]
fn folds_rows() {
    use Decision::{Accepted as Y, Pending as O, Rejected as N};

    let f = flow_file();
    let rows = f.diff().rows(Mode::Split, 1);
    let cases: [(&str, [Decision; 4], &[usize], &str); 6] = [
        ("nothing folded", [O, O, O, O], &[], "-H.--H.--H.--H.-"),
        (
            "first folded: context above goes, below stays for the next",
            [Y, O, O, O],
            &[0],
            "H--H.--H.--H.-",
        ),
        (
            "neighbours with one decision share a header",
            [Y, Y, O, O],
            &[0, 1],
            "H--H.--H.-",
        ),
        (
            "different decisions keep both headers",
            [Y, N, O, O],
            &[0, 1],
            "HH--H.--H.-",
        ),
        (
            "the current one in between stays open",
            [Y, Y, Y, O],
            &[0, 2],
            "H--H.--H--H.-",
        ),
        ("all folded: one header", [Y, Y, Y, Y], &[0, 1, 2, 3], "H"),
    ];
    for (name, states, folded, want) in cases {
        let got = shown(&rows, &folds(&rows, &hunk_states(states)), folded);
        assert_eq!(got, want, "{name}");
    }

    let context = Row {
        hunk: -1,
        ..Row::default()
    };
    let got = folds(&[context], &[]);
    assert!(
        got.len() == 1 && got[0].is_empty(),
        "a file without changes folds: {got:?}"
    );
}

/// The views carry it: a finished file names the next file.
#[test]
fn decide_names_next() {
    let s = open();
    let sum = s.finding_batch("codename", "").unwrap();
    let b = s.batch(&sum.id).unwrap();
    let files = &b.batch.files;
    assert!(
        files.len() >= 2 && b.first == files[0].path,
        "first = {:?} of {} files",
        b.first,
        files.len()
    );
    let fv = file_view(&s, &sum.id, &b.first);
    assert_eq!(fv.first, 0);
    assert_eq!(fv.folds.len(), fv.rows.len());
    assert!(!fv.hunks[0].folded);
    let res = accept(&s, &sum.id, &b.first);
    assert_eq!(res.next_file, files[1].path);
}

/// Stores a batch with one file and three changes far apart.
fn three_hunks(s: &Service) -> String {
    let base = "Zeile\n".repeat(40);
    let mut lines: Vec<&str> = base.split('\n').collect();
    for at in [2, 20, 37] {
        lines[at] = "Neu";
    }
    let mut f = File::new(NEXTCLOUD, &base, false);
    f.base_hash = String::new();
    f.add_version(Version {
        content: lines.join("\n"),
        author: Author::Ai,
        ..Version::default()
    });
    let b = Batch {
        id: new_id(),
        status: Status::Review,
        files: vec![f],
        ..Batch::default()
    };
    let id = b.id.clone();
    s.store().put(b).unwrap();
    id
}

/// A decision names the next open change after it, not the first open one of the file.
#[test]
fn decide_names_next_hunk() {
    let s = open();
    let id = three_hunks(&s);
    let hunks = file_view(&s, &id, NEXTCLOUD).hunks;
    let decide = |at: usize, decision| {
        s.decide(&id, NEXTCLOUD, &hunks[at].id, decision, "")
            .unwrap()
    };
    assert_eq!(decide(1, Decision::Accepted).next, 2, "after change 2");
    decide(1, Decision::Pending);
    assert_eq!(
        decide(2, Decision::Accepted).next,
        0,
        "after the last change"
    );
}
