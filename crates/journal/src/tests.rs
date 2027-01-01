use std::os::unix::fs::PermissionsExt;

use super::*;

fn entry(path: &str, second: i64) -> Entry {
    Entry {
        batch: "b".into(),
        path: path.into(),
        existed: true,
        before: "old\n".into(),
        after: "new\n".into(),
        time: Timestamp::from_second(second).unwrap(),
        ..Entry::default()
    }
}

/// An undo writes `before` back: each byte has to survive the file.
#[test]
fn keeps_every_text() {
    let dir = tempfile::tempdir().unwrap();
    let texts = [
        "",
        "\n",
        "---\n---\nx: 1\n---\n",
        "a\n---\n---\n",
        "  indented\n\ttab \n trailing  \n\n\n",
        "windows\r\nline\r\n",
        "no end",
        "null",
        "~",
        "2026-08-30",
        "1e3",
        "# heading: - x\n- 'quote' \"double\" \\ back",
        "Umlaut öäü ß 🦀 \u{a0}\u{2028}\u{feff}x\u{85}y\u{7}\u{0}",
        "\u{feff}bom\n",
        " ",
        "| table | x |\n|---|---|\n",
        "%YAML\n...\n",
    ];
    let journal = Journal::open(dir.path()).unwrap();
    let ids: Vec<_> = texts
        .iter()
        .map(|text| {
            journal
                .add(Entry {
                    before: (*text).into(),
                    ..entry("a", 1)
                })
                .unwrap()
        })
        .collect();

    let read = Journal::open(dir.path()).unwrap();
    for (text, id) in texts.iter().zip(ids) {
        assert_eq!(read.get(&id).unwrap().before, *text);
    }
}

#[test]
fn remembers_an_undo() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path().join("new");
    let journal = Journal::open(&dir).unwrap();
    let first = journal.add(entry("a.md", 1)).unwrap();
    let second = journal
        .add(Entry {
            follows: first.clone(),
            ..entry("a.md", 2)
        })
        .unwrap();
    journal.mark_undone(&second, Timestamp::UNIX_EPOCH).unwrap();
    assert!(matches!(
        journal.mark_undone("none", Timestamp::UNIX_EPOCH),
        Err(Error::Unknown)
    ));
    assert!(matches!(journal.get("none"), Err(Error::Unknown)));

    let read = Journal::open(&dir).unwrap();
    assert_eq!(read.list(0), journal.list(0));
    assert_eq!(read.list(1)[0].id, second);
    assert!(read.get(&second).unwrap().undone && !read.get(&first).unwrap().undone);
    assert_eq!(read.get(&second).unwrap().follows, first);
    assert_eq!(
        fs::metadata(dir.join(LOG_NAME))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

/// A crash while writing costs that record only.
#[test]
fn skips_a_broken_record() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path()).unwrap();
    let first = journal.add(entry("a.md", 1)).unwrap();
    let path = dir.path().join(LOG_NAME);
    let whole = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        format!("{whole}---\nid: x\nbefore: \"cut of\n{whole}"),
    )
    .unwrap();

    let read = Journal::open(dir.path()).unwrap();
    assert_eq!(read.list(0).len(), 2);
    assert_eq!(read.get(&first).unwrap().path, "a.md");
}

/// A record cut off inside a text still reads as YAML. It counts for nothing, and the next one
/// is not lost with it.
#[test]
fn survives_a_cut_in_a_text() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path()).unwrap();
    let text = "Zeile 1\nZeile 2\n";
    let long = Entry {
        before: text.into(),
        ..entry("a.md", 1)
    };
    journal.add(long).unwrap();
    let path = dir.path().join(LOG_NAME);
    let whole = fs::read_to_string(&path).unwrap();
    let cut = whole.find("Zeile 2").unwrap() + "Zeil".len();
    fs::write(&path, &whole[..cut]).unwrap();

    let journal = Journal::open(dir.path()).unwrap();
    assert!(journal.list(0).is_empty());
    let next = journal.add(entry("b.md", 2)).unwrap();
    let read = Journal::open(dir.path()).unwrap();
    assert_eq!(read.get(&next).unwrap().path, "b.md");
}

/// An entry without a time gets the present one, or it would count as cut off later.
#[test]
fn sets_a_missing_time() {
    let dir = tempfile::tempdir().unwrap();
    let journal = Journal::open(dir.path()).unwrap();
    let id = journal.add(entry("a.md", 0)).unwrap();
    let read = Journal::open(dir.path()).unwrap();
    assert!(read.get(&id).unwrap().time > Timestamp::UNIX_EPOCH);
}
