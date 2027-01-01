//! A world of its own for the real program: settings, data, socket and PATH.

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use hansei_config::{Config, Provider, ProviderKind};
use hansei_rpc::Client;
use hansei_testvault::TestVault;
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

const HANSEI: &str = env!("CARGO_BIN_EXE_hansei");
pub const PATIENCE: Duration = Duration::from_secs(10);
/// How often a test looks again.
pub const POLL: Duration = Duration::from_millis(20);

/// Asks a process to end.
pub fn terminate(id: u32) {
    signal(id, Signal::TERM);
}

pub fn signal(id: u32, signal: Signal) {
    let id = Pid::from_raw(id.try_into().unwrap()).unwrap();
    let _ = kill_process(id, signal);
}

pub struct World {
    dir: TempDir,
    pub vault: TestVault,
}

impl World {
    /// Without settings yet.
    pub fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            vault: hansei_testvault::new(),
        }
    }

    /// With settings whose only provider does not answer.
    pub fn with_settings() -> Self {
        let world = Self::new();
        let mut config = Config::new(&world.path("config.yaml"), &world.vault.config.vault);
        config.allow = vec!["IT".into()];
        config.language = "de".into();
        config.checks = world.vault.config.checks.clone();
        config.provider = "closed".into();
        config.providers = vec![Provider {
            name: "closed".into(),
            kind: ProviderKind::OpenAi,
            model: "m".into(),
            base_url: "http://127.0.0.1:1".into(),
            local: true,
            ..Provider::default()
        }];
        config.save().unwrap();
        world
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// Puts a shell script into the PATH of this world. Without a systemd-run there the
    /// real one is left alone.
    pub fn script(&self, name: &str, script: &str) -> String {
        let path = self.path(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
        path.to_str().unwrap().to_owned()
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(HANSEI);
        command
            .args(args)
            .current_dir(self.dir.path())
            .env("PATH", self.dir.path())
            .env("HANSEI_SOCKET", self.path("s"))
            .env("HANSEI_DATA", self.path("data"))
            .env("HANSEI_CONFIG", "config.yaml")
            .env("HANSEI_UPDATE_CHECK", "0")
            .env("HANSEI_KEY_CLAUDE", "geheim")
            // No real keyring: without an address zbus would take the bus in /run/user.
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env("XDG_RUNTIME_DIR", self.dir.path())
            .env_remove("VISUAL")
            .stdin(Stdio::null());
        command
    }

    pub fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// What the program printed; it has to succeed.
    pub fn prints(&self, args: &[&str]) -> String {
        let out = self.run(args);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {error}");
        String::from_utf8(out.stdout).unwrap()
    }

    /// What the program complained about; it has to fail.
    pub fn fails(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(!out.status.success(), "{args:?}");
        String::from_utf8(out.stderr).unwrap()
    }

    pub fn dial(&self) -> Client {
        Client::dial(&self.path("s")).unwrap()
    }

    /// The daemons of this world, by their environment.
    pub fn daemons(&self) -> Vec<u32> {
        let mark = format!("HANSEI_SOCKET={}\0", self.path("s").display());
        let processes = fs::read_dir("/proc").unwrap().flatten();
        processes
            .filter(|entry| {
                let environment = fs::read(entry.path().join("environ"));
                environment.is_ok_and(|e| String::from_utf8_lossy(&e).contains(&mark))
            })
            .map(|entry| entry.file_name().into_string().unwrap().parse().unwrap())
            .collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        for id in self.daemons() {
            terminate(id);
        }
        let deadline = Instant::now() + PATIENCE;
        while !self.daemons().is_empty() && Instant::now() < deadline {
            thread::sleep(POLL);
        }
    }
}
