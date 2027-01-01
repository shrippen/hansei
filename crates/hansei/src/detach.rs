use std::env;
use std::ffi::{OsStr, OsString};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use hansei_rpc::{Client, socket_path};

use crate::Result;
use crate::connect::load_config;

/// As the KDE app starts it.
const IDLE: &str = "15m";
const PATIENCE: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(100);
/// Runs a command in a systemd unit of its own: systemd ends everything in the unit of the
/// caller with it, e.g. when KRunner restarts. A scope keeps the caller's environment.
const OWN_UNIT: [&str; 6] = [
    "systemd-run",
    "--user",
    "--scope",
    "--quiet",
    "--collect",
    "--",
];

/// Starts a daemon if none answers and waits for its socket. An open terminal interface
/// answers too; the task then runs there.
pub fn ensure_daemon() -> Result {
    if answers() {
        return Ok(());
    }
    load_config()?; // the daemon would end at once and nobody would see why
    let program = env::current_exe()?.into_os_string();
    let daemon = [program, "daemon".into(), "--idle".into(), IDLE.into()];
    let in_unit: Vec<OsString> = OWN_UNIT.map(OsString::from).into();
    if start(&[in_unit.as_slice(), &daemon].concat()).is_ok() {
        return Ok(());
    }
    start(&daemon) // no systemd
}

/// Starts a command and waits until the socket answers or the command has ended.
fn start(command: &[OsString]) -> Result {
    let mut words = command.iter();
    let mut child = Command::new(words.next().map_or(OsStr::new(""), OsString::as_os_str))
        .args(words)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0) // Ctrl+C here does not reach it
        .spawn()?;
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        let has_ended = child.try_wait()?.is_some();
        if answers() {
            return Ok(()); // it, or another one that was faster
        }
        if has_ended {
            return Err(
                "the daemon does not start; run \"hansei daemon\" in a terminal to see why".into(),
            );
        }
        thread::sleep(POLL);
    }
    Err("the daemon does not answer".into())
}

fn answers() -> bool {
    Client::dial(&socket_path()).is_ok()
}
