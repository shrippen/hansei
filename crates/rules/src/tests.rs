use std::collections::BTreeMap;
use std::fs;

use hansei_config::Config;
use hansei_testvault::TestVault;
use hansei_vault::Vault;
use jiff::tz::TimeZone;
use jiff::{Timestamp, Zoned};
use serde_json::{Value, json};

use super::*;

fn open(config: &Config) -> Vault {
    let vault = Vault::open(config).unwrap();
    vault.scan();
    vault
}

fn at(time: &str) -> Zoned {
    time.parse::<Timestamp>().unwrap().to_zoned(TimeZone::UTC)
}

#[test]
fn check_finds_each_problem() {
    let TestVault { ref config, .. } = hansei_testvault::new();
    let report = check(&open(config), config, &at("2026-09-27T12:00:00Z"));

    let mut count = BTreeMap::new();
    for finding in &report.findings {
        *count.entry(finding.rule.as_str()).or_insert(0) += 1;
        assert!(!finding.excerpt.contains("Elbfeuer-2026!"), "secret shown");
        assert!(!finding.path.starts_with("Tagebuch"), "{finding:?}");
        assert!(!finding.path.starts_with("Projekte"), "{finding:?}");
    }
    let want = BTreeMap::from([
        ("secret", 1),
        ("codename", 2),
        ("frontmatter", 1),
        ("review", 1),
        ("dead-link", 2),
        ("compose", 1),
    ]);
    assert_eq!(count, want);
    assert_eq!((report.notes, report.clean), (7, 3));
    assert_eq!(report.summary[0].rule, Id::Secret.as_str());
}

/// Only the head of the table says that the column holds passwords, not the line alone.
#[test]
fn excerpts_hide_a_column() {
    let vault = hansei_testvault::new();
    let path = std::path::Path::new(&vault.config.vault).join("IT/Dienste/Nebelhorn/Nextcloud.md");
    let table = "| Dienst | Passwort |\n|---|---|\n| [[Fehlt]] ZeroNAS | geheim987 |\n";
    fs::write(&path, format!("# Nextcloud\n\n{table}")).unwrap();

    let report = check(
        &open(&vault.config),
        &vault.config,
        &at("2026-09-27T12:00:00Z"),
    );
    let of_row = report
        .findings
        .iter()
        .filter(|f| f.excerpt.contains("[[Fehlt]]"));
    let rules: Vec<&str> = of_row.map(|f| f.rule.as_str()).collect();
    assert!(
        rules.contains(&"secret") && rules.contains(&"dead-link"),
        "{rules:?}"
    );
    for finding in &report.findings {
        assert!(!finding.excerpt.contains("geheim987"), "{finding:?}");
    }
}

#[test]
fn rulebook_of_a_folder() {
    let TestVault { ref config, .. } = hansei_testvault::new();
    let folders = ["IT/Dienste".to_owned()];
    let book = rulebook(&open(config), config, &folders, Reader::LocalModel);
    assert_eq!(book.files.len(), 2);
    assert!(book.text.contains("Leuchtturm-Namen"));
    assert!(book.text.contains("Ändere nur"));
}

#[test]
fn codenames_skip_link_targets() {
    let names = BTreeMap::from([("ZeroWRT".to_owned(), String::new())]);
    let lines = [
        "![Bild](ZeroWRT%20-%20WireGuard.png)",
        "![[ZeroWRT - Firewall.png]]",
        "Der Router ZeroWRT läuft noch.",
    ];
    let found = checks::codenames(
        "x.md",
        &Text::new(&lines.join("\n")),
        &checks::compile_names(&names),
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].line, 3);
}

#[test]
fn outside_links_keeps_targets() {
    let got = outside_links(
        "ZeroNAS ![[ZeroNAS.png]] und [x](ZeroNAS.md) ZeroNAS",
        str::to_uppercase,
    );
    assert_eq!(got, "ZERONAS ![[ZeroNAS.png]] UND [X](ZeroNAS.md) ZERONAS");
}

#[test]
fn id_name_matches_json() {
    for id in ORDER {
        assert_eq!(serde_json::to_value(id).unwrap(), json!(id.as_str()));
    }
}

/// `testdata/golden.json` holds what the Go version reported for the same files.
#[test]
fn golden() {
    let golden: Value = serde_json::from_str(include_str!("../testdata/golden.json")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("vault");
    for (rel, content) in golden["files"].as_object().unwrap() {
        let full = root.join(rel);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, content.as_str().unwrap()).unwrap();
    }
    let settings = golden["config"].as_str().unwrap();
    let settings = settings.replace("VAULT", &root.to_string_lossy());
    let path = dir.path().join("config.yaml");
    fs::write(&path, settings).unwrap();
    let config = Config::load(&path).unwrap();
    let vault = open(&config);

    let now = at(golden["now"].as_str().unwrap());
    let report = serde_json::to_value(check(&vault, &config, &now)).unwrap();
    let want = &golden["report"];
    let findings = |v: &Value| v["findings"].as_array().unwrap().clone();
    for (got, want) in findings(&report).iter().zip(findings(want)) {
        assert_eq!(*got, want);
    }
    assert_eq!(report, *want);

    for (name, want) in golden["books"].as_object().unwrap() {
        let folders: Vec<String> =
            serde_json::from_value(want["folders"].clone()).unwrap_or_default();
        let reader = if name.starts_with("local") {
            Reader::LocalModel
        } else {
            Reader::ExternalModel
        };
        let book = rulebook(&vault, &config, &folders, reader);
        assert_eq!(book.text, want["text"].as_str().unwrap(), "{name}");
        assert_eq!(json!(book.files), want["files"], "{name}");
    }
}

/// The golden vault holds no token and no JWT; all kinds are named as in Go.
#[test]
fn secret_kinds_are_named() {
    let content = "sk-ant-erfunden-erfunden-1234\neyJerfunden00.erfunden0000.erfunden0000\n";
    let found = checks::secrets("x.md", &Text::new(content));
    let names: Vec<&str> = found.iter().map(|f| f.detail.as_str()).collect();
    assert_eq!(names, ["token", "jwt"]);
}

#[test]
fn rulebook_paths_keep_marks() {
    assert_eq!(book::quoted("IT/U\u{308}.md"), "\"IT/U\u{308}.md\"");
    assert_eq!(book::quoted(r#"a"b\c"#), r#""a\"b\\c""#);
}
