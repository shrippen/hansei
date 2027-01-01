use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use hansei_testvault::TestVault;

use super::*;

fn open() -> (TestVault, Vault) {
    let test = hansei_testvault::new();
    let vault = Vault::open(&test.config).unwrap();
    vault.scan();
    (test, vault)
}

#[test]
fn keeps_to_the_scope() {
    let (_test, vault) = open();
    for note in vault.notes() {
        assert!(
            !note.path.starts_with("Tagebuch/") && !note.path.starts_with("Projekte/"),
            "indexed: {}",
            note.path
        );
    }
    assert!(matches!(
        vault.read("Tagebuch/2026-09-20.md"),
        Err(Error::OutOfScope)
    ));
    assert!(matches!(
        vault.read_rule("Tagebuch/2026-09-20.md"),
        Err(Error::OutOfScope)
    ));
    assert!(matches!(
        vault.write("Projekte/x.md", "x"),
        Err(Error::OutOfScope)
    ));
    assert!(matches!(
        vault.remove("Projekte/Harbour Lights.md"),
        Err(Error::OutOfScope)
    ));
    assert!(vault.search("nichtlesen123", &[], 0).is_empty());
}

#[test]
fn rejects_bad_paths() {
    let (_test, vault) = open();
    for path in [
        "",
        ".md",
        "../x.md",
        "/etc/passwd.md",
        "IT/../Tagebuch/2026-09-20.md",
        "IT/./x.md",
        "IT//x.md",
        "IT/.obsidian/x.md",
        "IT/x.txt",
        "IT\\x.md",
        "IT/x\0.md",
    ] {
        assert!(
            matches!(vault.read(path), Err(Error::BadPath)),
            "{path:?} accepted"
        );
        assert!(!vault.allowed(path));
    }
}

#[test]
fn a_link_does_not_lead_out() {
    let (_test, vault) = open();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("note.md"), "von draußen").unwrap();
    symlink(outside.path(), vault.root().join("IT/link")).unwrap();
    symlink(
        outside.path().join("note.md"),
        vault.root().join("IT/file.md"),
    )
    .unwrap();
    vault.scan();

    assert!(vault.write("IT/link/evil.md", "x").is_err());
    assert!(vault.write("IT/link/new/evil.md", "x").is_err());
    assert!(vault.read("IT/link/note.md").is_err());
    assert!(vault.read("IT/file.md").is_err());
    assert!(vault.search("von draußen", &[], 0).is_empty());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
}

#[test]
fn links_and_writes() {
    let (_test, vault) = open();
    assert!(
        vault.link_exists("Harbour Lights"),
        "a note out of scope resolves"
    );
    assert!(
        vault.link_exists("2026-09-20"),
        "a blocked note counts as existing"
    );
    assert!(!vault.link_exists("Gibt es nicht"));
    assert_eq!(vault.backlinks("IT/Geräte/Nebelhorn.md").len(), 2);

    let text = "# Neu\n[[Nebelhorn]]\n";
    vault.write("IT/Neu/Notiz.md", text).unwrap();
    assert_eq!(
        vault.read("IT/Neu/Notiz.md").unwrap().as_deref(),
        Some(text)
    );
    assert_eq!(vault.backlinks("IT/Geräte/Nebelhorn.md").len(), 3);
    assert_eq!(
        fs::read_dir(vault.root().join("IT/Neu")).unwrap().count(),
        1,
        "the temporary file is left over"
    );

    vault.remove("IT/Neu/Notiz.md").unwrap();
    assert_eq!(vault.read("IT/Neu/Notiz.md").unwrap(), None);
    assert!(vault.note("IT/Neu/Notiz.md").is_none());
}

#[test]
fn a_write_keeps_the_rights() {
    let (_test, vault) = open();
    let file = vault.root().join("IT/Design.md");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    vault.write("IT/Design.md", "x").unwrap();
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & MODE_BITS,
        0o600
    );
}

/// A text that is no UTF-8 would come back changed: refuse it instead.
#[test]
fn refuses_other_encodings() {
    let (_test, vault) = open();
    fs::write(vault.root().join("IT/latin1.md"), b"Gr\xf6\xdfe").unwrap();
    vault.scan();
    assert!(vault.read("IT/latin1.md").is_err());
    assert!(vault.note("IT/latin1.md").is_none());
}

#[test]
fn resolves_like_obsidian() {
    let (_test, vault) = open();
    vault.write("IT/Geräte/Alt/Nebelhorn.md", "x").unwrap();
    assert_eq!(
        vault.resolve("nebelhorn.md").as_deref(),
        Some("IT/Geräte/Nebelhorn.md"),
        "the shortest path"
    );
    assert_eq!(
        vault.resolve("Alt/Nebelhorn").as_deref(),
        Some("IT/Geräte/Alt/Nebelhorn.md")
    );
    assert_eq!(vault.resolve("Neu/Nebelhorn"), None);
    assert_eq!(vault.resolve(" "), None);
}

#[test]
fn searches_all_words() {
    let (_test, vault) = open();
    let hits = vault.search("NAS sw-nas01", &["IT/Geräte".into()], 0);
    assert_eq!(
        hits,
        [Hit {
            path: "IT/Geräte/Nebelhorn.md".into(),
            line: 6,
            text: "NAS im Studio. Früher SW-NAS01.".into()
        }]
    );
    assert_eq!(vault.search("e", &[], 2).len(), 2);
    assert!(vault.search("  ", &[], 0).is_empty());
}

#[test]
fn reads_the_frontmatter() {
    let (front, end) = frontmatter("---\nletzte Prüfung: 2026-08-30\ntags:\n  - IT\n---\n# X\n");
    assert_eq!(end, 5);
    assert_eq!(front_string(&front["letzte Prüfung"]), "2026-08-30");
    assert_eq!(front_string(&front["tags"]), "IT");

    for (yaml, want) in [
        ("2026-8-3 10:00:00", "2026-08-03"),
        ("2026-08-03T10:00:00+02:00", "2026-08-03"),
        ("2026-08-03 abends", "2026-08-03 abends"),
        ("true", "true"),
        ("5", "5"),
        ("", ""),
        ("[a, 2]", "a, 2"),
    ] {
        let (front, _) = frontmatter(&format!("---\r\nx: {yaml}\r\n---\r\n"));
        assert_eq!(front_string(&front["x"]), want, "{yaml}");
    }
    for broken in [
        "",
        "# X",
        "---\nx: [\n---\n",
        "---\nx: 1\n",
        "---\n- a\n---\n",
    ] {
        assert_eq!(frontmatter(broken), (Fields::new(), 0), "{broken:?}");
    }
    assert_eq!(frontmatter("---\n---\n").1, 2);
}

#[test]
fn finds_headings_outside_of_code() {
    let note = Note::parse(
        "IT/a.md",
        "---\n# no: 1\n---\n# A\n```\n# b\n```\n #tag\n## C d\r\n",
    );
    assert_eq!(note.headings, ["# A", "## C d"]);
}

/// A template nobody filled in is no frontmatter.
#[test]
fn a_block_as_key_is_no_frontmatter() {
    let (front, end) = frontmatter("---\nx: {{date}}\n---\n");
    assert!(front.is_empty());
    assert_eq!(end, 0);
}

/// Σ at the end of a name has two small forms; the folder part must match all the same.
#[test]
fn a_link_with_folder_ignores_case() {
    let (_test, vault) = open();
    vault.write("IT/ΟΔΟΣ.md", "x").unwrap();
    assert_eq!(vault.resolve("IT/ΟΔΟΣ").as_deref(), Some("IT/ΟΔΟΣ.md"));
}

/// Only the name of an attachment in a blocked folder is known: the link is not dead.
#[test]
fn a_blocked_attachment_exists() {
    let (_test, vault) = open();
    fs::write(vault.root().join("Tagebuch/Plan.png"), "x").unwrap();
    vault.scan();
    assert!(vault.link_exists("Plan.png"));
}

#[test]
fn links_in_tables() {
    let found =
        links("| [[IT/Dienste/Eredin/Borgmatic\\|Borgmatic]] | [[Plain]] | [[Plain#x|y]] |");
    assert_eq!(found, ["IT/Dienste/Eredin/Borgmatic", "Plain"]);
}

#[test]
fn rulebook_notes_are_editable() {
    let (_test, vault) = open();
    assert!(vault.allowed("agent.md"));
    assert!(!vault.allowed("other-root-note.md"));
}

/// The folder list shows a blocked folder but never looks into it, and carries the scope.
#[test]
fn lists_folders() {
    let mut test = hansei_testvault::new();
    test.config.local_only = vec!["IT/Dienste".into()];
    let vault = Vault::open(&test.config).unwrap();
    for dir in [
        "Tagebuch/Geheim",
        ".obsidian/plugins",
        "IT/Dienste/Nebelhorn/Tief",
    ] {
        fs::create_dir_all(vault.root().join(dir)).unwrap();
    }

    let folder = |path: &str| Folder {
        path: path.into(),
        allowed: false,
        blocked: false,
        local_only: false,
    };
    let got = vault.folders(3);
    for want in [
        Folder {
            allowed: true,
            ..folder("IT")
        },
        Folder {
            allowed: true,
            local_only: true,
            ..folder("IT/Dienste")
        },
        Folder {
            allowed: true,
            local_only: true,
            ..folder("IT/Dienste/Nebelhorn")
        },
        Folder {
            blocked: true,
            ..folder("Tagebuch")
        },
        folder("Projekte"),
    ] {
        assert!(got.contains(&want), "{want:?} missing in {got:?}");
    }
    for path in ["Tagebuch/Geheim", ".obsidian", "IT/Dienste/Nebelhorn/Tief"] {
        assert!(!got.iter().any(|f| f.path == path), "listed {path}");
    }
}

/// The settings change while the program runs.
#[test]
fn a_new_scope_counts_at_once() {
    let (mut test, vault) = open();
    test.config.block.push("IT/Geräte".into());
    vault.set_scope(&test.config);
    assert!(matches!(
        vault.read("IT/Geräte/Nebelhorn.md"),
        Err(Error::OutOfScope)
    ));
    vault.scan();
    assert!(vault.note("IT/Geräte/Nebelhorn.md").is_none());
    assert!(vault.link_exists("Nebelhorn"));
}

/// The fingerprint is stored with a proposal; it must not change.
#[test]
fn hashes() {
    assert_eq!(hash(""), "e3b0c44298fc1c149afbf4c8");
}
