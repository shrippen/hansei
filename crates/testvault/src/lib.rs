//! Small vaults and settings for tests.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use hansei_config::{Config, Rulebook};
use tempfile::TempDir;

/// A small IT documentation with one problem of each kind.
pub const FILES: &[(&str, &str)] = &[
    (
        "IT/Design.md",
        "# Konventionen\n\nHostnamen: Leuchtturm-Namen. Keine Klartext-Secrets.\n",
    ),
    (
        "agent.md",
        "# Agent\n\nÄndere nur, was der Auftrag verlangt.\n",
    ),
    (
        "IT/Dienste/Nebelhorn/Nextcloud.md",
        "---\nGerät: \"[[Nebelhorn]]\"\nletzte Prüfung: 2025-01-10\n---\n# Nextcloud\n\nLäuft auf SW-NAS01.\n\n## Zugang\n- Passwort: Elbfeuer-2026!\n\n## Backup\nRestic nach [[Borg Backup Server]].\n",
    ),
    (
        "IT/Dienste/Nebelhorn/Immich.md",
        "---\nGerät: \"[[Nebelhorn]]\"\nBackup via: Borg\nletzte Prüfung: 2026-09-01\n---\n# Immich\n\n```yaml\nservices:\n  immich:\n    image: ghcr.io/immich-app/immich-server:release\n```\n",
    ),
    (
        "IT/Geräte/Nebelhorn.md",
        "---\nIPs: [192.168.10.5]\n---\n# Nebelhorn\n\nNAS im Studio. Früher SW-NAS01.\n",
    ),
    (
        "IT/Dienste/deprecated/Alt.md",
        "---\ndeprecated: true\n---\n# Alt\n\nLief auf SW-NAS01.\n",
    ),
    (
        "Projekte/Harbour Lights.md",
        "# Harbour Lights\n\nKein IT-Thema.\n",
    ),
    (
        "Tagebuch/2026-09-20.md",
        "# Tagebuch\n\nPrivat. Passwort: nichtlesen123\n",
    ),
    (
        "IT/Anleitungen/Restore.md",
        "# Restore\n\nSiehe [[Harbour Lights]] und [[2026-09-20]] und [[Gibt es nicht]].\n",
    ),
];

/// A vault in a temporary folder that goes away with this value.
pub struct TestVault {
    pub config: Config,
    dir: TempDir,
}

impl TestVault {
    /// The temporary folder; the vault is its sub folder `vault`.
    pub fn dir(&self) -> PathBuf {
        self.dir.path().to_owned()
    }
}

/// Writes [`FILES`] into a temporary folder and returns settings that match.
///
/// # Panics
/// When the temporary folder cannot be written.
pub fn new() -> TestVault {
    let dir = tempfile::tempdir().expect("temporary folder");
    let root = dir.path().join("vault");
    for (rel, content) in FILES {
        let full = root.join(rel);
        fs::create_dir_all(full.parent().expect("a note lies in a folder")).expect("folder");
        fs::write(full, content).expect("note");
    }

    let list = |items: &[&str]| items.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
    let mut config = Config::new(&dir.path().join("config.yaml"), &root.to_string_lossy());
    config.allow = list(&["IT"]);
    config.block = list(&["Tagebuch"]);
    config.default_rules = list(&["agent.md"]);
    config.rulebooks = vec![Rulebook {
        folder: "IT".into(),
        files: Some(list(&["IT/Design.md", "agent.md"])),
    }];
    config.checks.codenames = BTreeMap::from([("SW-NAS01".into(), "Nebelhorn".into())]);
    config.checks.required =
        BTreeMap::from([("IT/Dienste".into(), list(&["Gerät", "Backup via"]))]);
    config.checks.review_field = "letzte Prüfung".into();
    config.checks.review_days = 180;
    TestVault { config, dir }
}
