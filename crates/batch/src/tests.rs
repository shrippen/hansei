use std::collections::HashSet;
use std::fs;

use super::*;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).unwrap()
}

fn file(base: &str, content: &str) -> File {
    let mut file = File {
        path: "IT/a.md".into(),
        base: base.into(),
        base_hash: hansei_vault::hash(base),
        ..File::default()
    };
    file.add_version(Version {
        content: content.into(),
        ..Version::default()
    });
    file
}

#[test]
fn stores_and_loads() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let text = "---\nx: ja\n---\n# Größe \n\n\tcode\r\n  \nnull";
    let mut batch = Batch {
        id: "a/b.1".into(),
        sources: Some(vec![]),
        updated: at(5),
        ..Batch::default()
    };
    batch.files.push(file("old\n", text));
    batch.files[0].decide("h1", Decision::Rejected);
    batch.add_message(Message {
        text: "warum?".into(),
        question: true,
        ..Message::default()
    });
    store.put(batch.clone()).unwrap();
    store
        .put(Batch {
            id: "late".into(),
            updated: at(i64::from(u32::MAX)),
            ..Batch::default()
        })
        .unwrap();
    store
        .put(Batch {
            id: "gone".into(),
            status: Status::Discarded,
            ..Batch::default()
        })
        .unwrap();

    let read = Store::open(dir.path()).unwrap();
    let ids: Vec<_> = read.all().iter().map(|b| b.id.as_str()).collect();
    assert_eq!(ids, ["late", "a/b.1"]);
    let got = read.get("a/b.1").unwrap();
    assert_eq!(
        serde_json::to_value(got).unwrap(),
        serde_json::to_value(&batch).unwrap()
    );
    assert_eq!(got.files[0].content(), text);
    assert_eq!(
        read.get("late").unwrap().sources,
        None,
        "unknown is not empty"
    );
    assert!(matches!(read.get("none"), Err(Error::NotFound)));
}

/// What the Go version wrote is JSON, which is YAML too: renaming the file is enough to move.
#[test]
fn reads_what_go_wrote() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("batches")).unwrap();
    let json = r#"{"id":"1","title":"T","sources":null,"source":"import","status":"review","created":"2026-09-28T01:11:21.8+02:00",
     "updated":"2026-09-28T01:11:21.8+02:00","files":[{"path":"a.md","base":"x\u003e\t\n","baseHash":"h","exists":true,"versions":[{"n":1,
     "content":"y\n","author":"import","created":"2026-09-28T01:11:21.8+02:00"}],"current":0,"decisions":{},"status":"open"}],
     "thread":[],"usage":{"in":1,"out":2},"importDir":"/q"}"#;
    fs::write(dir.path().join("batches/1.yaml"), json).unwrap();
    let store = Store::open(dir.path()).unwrap();
    let batch = store.get("1").unwrap();
    assert_eq!(
        (
            batch.source,
            batch.import_dir.as_str(),
            batch.files[0].base.as_str()
        ),
        (Source::Import, "/q", "x>\t\n")
    );
}

#[test]
fn a_failed_save_stays_known() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store
        .put(Batch {
            id: "a".into(),
            ..Batch::default()
        })
        .unwrap();
    fs::remove_dir_all(dir.path().join("batches")).unwrap();

    assert!(store.save("a").is_err());
    assert!(store.get("a").unwrap().save_error.is_some());
    assert!(
        store
            .put(Batch {
                id: "b".into(),
                ..Batch::default()
            })
            .is_err()
    );
    assert!(store.get("b").is_err());

    fs::create_dir(dir.path().join("batches")).unwrap();
    store.save("a").unwrap();
    assert!(store.get("a").unwrap().save_error.is_none());
}

#[test]
fn claims_of_open_and_past_batches() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    for (id, status, created, claims) in [
        ("1", Status::Review, 1, vec!["z", "a"]),
        ("2", Status::Done, 5, vec!["x"]),
        ("3", Status::Discarded, 3, vec!["x", "y"]),
    ] {
        let claims = claims.into_iter().map(str::to_owned).collect();
        store
            .put(Batch {
                id: id.into(),
                status,
                created: at(created),
                claims,
                ..Batch::default()
            })
            .unwrap();
    }
    let claims = store.claims();
    assert_eq!(claims.open, ["a", "z"]);
    assert_eq!(
        claims.past.into_iter().collect::<Vec<_>>(),
        [("x".into(), at(5)), ("y".into(), at(3))]
    );
}

#[test]
fn counts_and_columns() {
    let mut batch = Batch {
        status: Status::Review,
        ..Batch::default()
    };
    batch.files.push(file("a\nb\nc\nd\ne\n", "A\nb\nc\nd\nE\n"));
    let hunks = batch.files[0].diff().hunks.clone();
    assert_eq!((hunks.len(), batch.files[0].open()), (2, 2));
    batch.files[0].decide(&hunks[0].id, Decision::Accepted);
    assert_eq!(
        batch.counts(),
        Counts {
            files: 1,
            hunks: 2,
            accepted: 1,
            ..Counts::default()
        }
    );
    batch.files[0].decide(&hunks[0].id, Decision::Pending);
    assert_eq!(batch.files[0].open(), 2);

    assert_eq!(batch.column(), Column::Review);
    batch.add_message(Message {
        question: true,
        ..Message::default()
    });
    assert_eq!(batch.column(), Column::Feedback);
    batch.add_message(Message {
        role: Author::User,
        ..Message::default()
    });
    assert_eq!(
        (batch.column(), batch.open_questions()),
        (Column::Review, 0)
    );
    batch.revising = true;
    batch.status = Status::Working;
    assert_eq!(batch.column(), Column::Feedback);
}

#[test]
fn a_new_version_gives_a_new_diff() {
    let mut file = file("a\n", "b\n");
    let first = file.diff();
    assert!(Arc::ptr_eq(&first, &file.diff()));
    assert_eq!(
        file.add_version(Version {
            content: "c\n".into(),
            ..Version::default()
        })
        .n,
        2
    );
    assert_eq!(file.diff().hunks[0].new_lines, ["c"]);
    file.current = 0;
    assert_eq!(file.diff().hunks[0].new_lines, ["b"]);
}

#[test]
fn explains_a_change_by_its_text() {
    let mut file = file("alt\nweg\nx\n", "neu\nx\n");
    let change = |before: &str, after: &str, reason: &str| Change {
        before: before.into(),
        after: after.into(),
        reason: reason.into(),
        ..Change::default()
    };
    let hunk = file.diff().hunks[0].clone();
    let reason = |file: &File| file.explanation(&hunk).map(|c| c.reason.clone());
    assert_eq!(reason(&file), None);
    file.versions[0].changes = vec![
        change(" alt ", "anders", "old text"),
        change("", "", "nothing"),
    ];
    assert_eq!(reason(&file).as_deref(), Some("old text"));
    file.versions[0].changes.push(change("weg", "", "deleted"));
    assert_eq!(reason(&file).as_deref(), Some("deleted"));
    file.versions[0]
        .changes
        .insert(0, change("", "neu\n", "new text"));
    assert_eq!(reason(&file).as_deref(), Some("new text"));
}

#[test]
fn imports_the_old_queue() {
    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = dir.path().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write("batch-a-secrets/IT/Neu.md.proposed", "neu\n");
    write("batch-a-secrets/IT/Alt.md.proposed", "besser\n");
    write(
        "batch-a-secrets/IT/Alt.md.review.json",
        r#"{"comments":[{"author":"user","text":"gut","timestamp":"2026-09-01T10:00:00+02:00"},{"author":"claude","text":"ok"}]}"#,
    );
    write("batch-a-secrets/IT/Gleich.md.proposed", "gleich\n");
    write("batch-a-secrets/Tagebuch/x.md.proposed", "geheim\n");
    write("batch-b-gleich/IT/Gleich.md.proposed", "gleich\n");
    write("batch-c-known/IT/Neu.md.proposed", "neu\n");
    write("status.txt", "");

    let read = |rel: &str| match rel {
        "IT/Alt.md" => Ok(Some("alt\n".to_owned())),
        "IT/Gleich.md" => Ok(Some("gleich\n".to_owned())),
        "IT/Neu.md" => Ok(None),
        _ => Err("blocked"),
    };
    let known = HashSet::from([dir
        .path()
        .join("batch-c-known")
        .to_string_lossy()
        .into_owned()]);
    let batches = legacy_batches(dir.path(), read, &known).unwrap();

    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    assert_eq!(
        (batch.title.as_str(), batch.topic.as_str()),
        ("Secrets", "Secrets")
    );
    let files: Vec<_> = batch
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.exists))
        .collect();
    assert_eq!(files, [("IT/Alt.md", true), ("IT/Neu.md", false)]);
    assert_eq!(
        batch.sources.as_ref().unwrap().len(),
        4,
        "the blocked note was a source too"
    );
    let thread: Vec<_> = batch
        .thread
        .iter()
        .map(|m| (m.role, m.text.as_str()))
        .collect();
    assert_eq!(thread, [(Author::User, "gut"), (Author::Ai, "ok")]);
}

#[test]
fn ids_sort_by_time() {
    let id = new_id();
    assert_eq!(id.len(), "20260927-141205-3fa9".len(), "{id}");
    assert_ne!(id, new_id());
}
