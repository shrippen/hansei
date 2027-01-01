//! The commands for scripts and the daemon.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::thread;
use std::time::Instant;

use hansei_config::Config;
use hansei_rpc::Client;
use hansei_service::Api;

use crate::world::{PATIENCE, POLL, World, terminate};

/// Stands for systemd-run: a scope keeps the environment and folder of the caller, a service
/// gets neither.
const FAKE_SYSTEMD: &str = r#"#!/bin/sh
echo "$@" >> "$0.args"
case "$*" in *--scope*) ;; *) exit 0 ;; esac
while [ "$1" != "--" ]; do shift; done
shift
exec "$@"
"#;

/// Puts a systemd-run into the PATH; without one the test leaves the real one alone.
fn add_systemd(world: &World, script: &str) {
    let path = world.path("systemd-run");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
}

/// A detached task starts the daemon once; the task is in its list when the command has ended.
#[test]
fn detached_task() {
    let world = World::new();
    let error = world.fails(&["auftrag", "--detach", "--", "Alte Namen ersetzen"]);
    assert!(error.contains("hansei init"), "{error}");

    let world = World::with_settings();
    for text in ["--alte Namen ersetzen", "Noch eins"] {
        world.prints(&["auftrag", "--detach", "--", text]);
    }
    assert_eq!(world.daemons().len(), 1);
    let batches = world.dial().batches().unwrap();
    let titles: Vec<&str> = batches.iter().map(|b| b.title.as_str()).collect();
    assert_eq!(titles.len(), 2);
    assert!(titles.contains(&"--alte Namen ersetzen"), "{titles:?}");
}

/// Under systemd the daemon gets a unit of its own, or it ends with the unit of the caller. It
/// still sees what the caller sees: settings in the current folder and a key.
#[test]
fn daemon_has_its_own_unit() {
    let world = World::with_settings();
    add_systemd(&world, FAKE_SYSTEMD);
    world.prints(&["auftrag", "--detach", "Namen"]);
    let args = fs::read_to_string(world.path("systemd-run.args")).unwrap();
    assert!(args.contains("--scope"), "{args}");
    assert!(
        !args.contains("geheim"),
        "a key on the command line: {args}"
    );
}

/// Without a systemd that answers, the daemon starts all the same.
#[test]
fn daemon_without_systemd() {
    let world = World::with_settings();
    add_systemd(&world, "#!/bin/sh\nexit 1\n");
    world.prints(&["auftrag", "--detach", "Namen"]);
    assert_eq!(world.daemons().len(), 1);
}

/// A signal ends the daemon; it takes its socket along and frees the data folder.
#[test]
fn a_signal_ends_the_daemon() {
    let world = World::with_settings();
    let mut daemon = world.command(&["daemon"]).spawn().unwrap();
    let deadline = Instant::now() + PATIENCE;
    while Client::dial(&world.path("s")).is_err() {
        assert!(Instant::now() < deadline);
        thread::sleep(POLL);
    }
    assert!(world.fails(&["daemon"]).contains("another Hansei process"));
    terminate(daemon.id());
    assert!(daemon.wait().unwrap().success());
    assert!(!world.path("s").exists());
    world.prints(&["batches"]);
}

/// The first settings; existing ones stay without --force.
#[test]
fn first_settings() {
    let world = World::new();
    let vault = world.vault.config.vault.clone();
    assert!(world.fails(&["init"]).contains("--vault is required"));
    let init = [
        "init", "--vault", &vault, "--allow", "IT", "--block", "Tagebuch",
    ];
    assert_eq!(world.prints(&init), "wrote config.yaml\n");
    assert!(world.fails(&init).contains("--force"));
    world.prints(&["init", "--force", "--vault", &vault, "--allow", "IT"]);

    let config = Config::load(&world.path("config.yaml")).unwrap();
    assert_eq!((config.vault, config.allow), (vault, vec!["IT".to_owned()]));
    assert!(config.block.is_empty());
}

/// The commands for scripts, without a daemon.
#[test]
fn commands_for_scripts() {
    let world = World::with_settings();
    let findings = world.prints(&["befunde"]);
    assert!(findings.starts_with("6 notes, "), "{findings}");
    let json: serde_json::Value =
        serde_json::from_str(&world.prints(&["findings", "-json"])).unwrap();
    assert_eq!(json["notes"], 6);

    let made = world.prints(&["befunde", "--batch", "dead-link"]);
    assert!(made.contains("failed: "), "{made}");
    let list = world.prints(&["batches"]);
    assert_eq!(list.lines().count(), 1, "{list}");
    assert!(list.contains("  failed    "), "{list}");

    assert!(world.fails(&["key", "set"]).contains("usage"));
    assert!(world.fails(&["auftrag"]).contains("text missing"));
    assert!(world.fails(&["nope"]).contains("unknown command"));
    assert_eq!(world.run(&["batches", "--nope"]).status.code(), Some(2));
    assert!(world.prints(&["version"]).starts_with("hansei "));
}
