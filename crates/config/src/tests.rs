use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::*;

fn load(yaml: &str) -> Result<Config, Error> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.yaml");
    fs::write(&path, yaml).unwrap();
    Config::load(&path)
}

#[test]
fn fills_defaults() {
    let config =
        load("vault: /notes\nallow:\nblock: [\" /Diary/ \", Diary, ./Personen]\n").unwrap();
    assert!(config.allow.is_empty());
    assert_eq!(config.block, ["Diary", "Personen"]);
    assert_eq!(
        (
            config.max_batch_files,
            config.max_turns,
            config.checks.review_days
        ),
        (15, 40, 180)
    );
    assert_eq!(
        (config.provider.as_str(), config.providers.len()),
        ("claude", 1)
    );
    assert_eq!(config.style, Style::System);
}

#[test]
fn rejects_what_makes_the_vault_unusable() {
    for (yaml, want) in [
        ("", "vault is not set"),
        ("vault: notes", "absolute path"),
        ("vault: /n\nprovider: other", "not configured"),
        ("vault: /n\nproviders: [{name: andon}]", "reserved"),
        ("vault: /n\nandon: {url: andon.lan}", "http://"),
        ("vault: /n\nmonth_limit: -1", "no amount"),
        ("vault: /n\nmonth_limit: .nan", "no amount"),
        ("vault: /n\nstyle: pink", "pink"),
        ("vault: [", "config"),
    ] {
        let error = load(yaml).unwrap_err().to_string();
        assert!(error.contains(want), "{yaml:?}: {error}");
    }
    assert!(matches!(
        Config::load(Path::new("/nowhere/config.yaml")),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn saves_what_it_loads() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new").join("config.yaml");
    let mut config = Config::new(&path, "/notes");
    config.allow = vec!["IT".into()];
    config.style = Style::KanteLight;
    config
        .checks
        .codenames
        .insert("ZeroNAS".into(), String::new());
    config.checks.dead_links = Some(false);
    config.providers[0].kind = ProviderKind::OpenAi;
    config.save().unwrap();

    assert_eq!(Config::load(&path).unwrap(), config);
    assert!(fs::read_to_string(&path).unwrap().contains("kind: openai"));
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn the_innermost_folder_wins() {
    let config = load(
        "vault: /n\ndefault_rules: [agent.md]\nrulebooks:\n  - {folder: IT, files: [IT/Design.md, agent.md]}\n  - {folder: IT/Dienste/, files: [IT/Dienste.md]}\n  - {folder: IT/Leer}\nchecks:\n  required:\n    IT: [Stand]\n    IT/Dienste: [Gerät]\n",
    )
    .unwrap();
    assert_eq!(
        config.rulebook_files("IT/Dienste/Nebelhorn"),
        ["IT/Dienste.md"]
    );
    assert_eq!(
        config.rulebook_files("IT/Geräte"),
        ["IT/Design.md", "agent.md"]
    );
    assert_eq!(config.rulebook_files("IT/Leer"), ["agent.md"]);
    assert_eq!(config.rulebook_files("ITX"), ["agent.md"]);
    assert_eq!(
        config.rule_files(),
        ["agent.md", "IT/Design.md", "IT/Dienste.md"]
    );
    assert_eq!(config.required_keys("IT/Dienste/a.md"), ["Gerät"]);
    assert!(config.required_keys("Projekte/a.md").is_empty());
}

#[test]
fn cleans_folders() {
    for (folder, want) in [
        (" /IT//Dienste/../Geräte/ ", "IT/Geräte"),
        (".", ""),
        ("/", ""),
        ("/../IT", "IT"),
        ("../IT", "../IT"),
        ("IT/..", ""),
    ] {
        assert_eq!(clean_folder(folder), want, "{folder:?}");
    }
    assert!(within("IT/Dienste/a.md", "IT") && within("IT", "IT") && within("a.md", ""));
    assert!(!within("ITX/a.md", "IT"));
}
