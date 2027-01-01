//! The terminal interface in a real pseudo terminal.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Child;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Instant;

use rustix::process::Signal;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{LocalModes, Winsize, tcgetattr, tcsetwinsize};

use crate::world::{PATIENCE, POLL, World, signal};

const SIZE: Winsize = Winsize {
    ws_row: 40,
    ws_col: 140,
    ws_xpixel: 0,
    ws_ypixel: 0,
};
const SHOW_CURSOR: &str = "\x1b[?25h";
const LEAVE_SCREEN: &str = "\x1b[?1049l";

struct Terminal {
    child: Child,
    /// Our end, and the one of the program.
    keys: File,
    inner: File,
    output: Receiver<Vec<u8>>,
    seen: String,
}

impl Terminal {
    fn open(world: &World, editor: &str) -> Self {
        let keys = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&keys).unwrap();
        unlockpt(&keys).unwrap();
        let name = ptsname(&keys, Vec::new()).unwrap();
        let name = Path::new(std::ffi::OsStr::from_bytes(name.as_bytes()));
        let inner = OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
            .unwrap();
        tcsetwinsize(&inner, SIZE).unwrap();

        let child = world
            .command(&[])
            .env("TERM", "xterm-256color")
            .env("EDITOR", editor)
            .env("PATH", "/usr/bin:/bin")
            .stdin(inner.try_clone().unwrap())
            .stdout(inner.try_clone().unwrap())
            .spawn()
            .unwrap();
        let keys = File::from(keys);
        let (sender, output) = channel();
        let mut reading = keys.try_clone().unwrap();
        thread::spawn(move || {
            let mut part = [0; 4096];
            while let Ok(count) = reading.read(&mut part) {
                if count == 0 || sender.send(part[..count].to_vec()).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            keys,
            inner,
            output,
            seen: String::new(),
        }
    }

    fn press(&mut self, keys: &str) {
        self.seen.clear();
        self.keys.write_all(keys.as_bytes()).unwrap();
    }

    /// Waits until the program has drawn a text since the last key.
    fn wait_for(&mut self, text: &str) {
        let deadline = Instant::now() + PATIENCE;
        while !self.seen.contains(text) {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(part) = self.output.recv_timeout(left) else {
                panic!("no {text:?} in {:?}", self.seen);
            };
            self.seen += &String::from_utf8_lossy(&part);
        }
    }

    /// Whether keys go to the program one by one.
    fn is_raw(&self) -> bool {
        let modes = tcgetattr(&self.inner).unwrap().local_modes;
        !modes.contains(LocalModes::ICANON)
    }

    /// Waits for the end; the terminal is as before.
    fn ends(&mut self) {
        let deadline = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "still runs");
            thread::sleep(POLL);
        };
        assert!(status.success());
        assert!(!self.is_raw());
        self.wait_for(LEAVE_SCREEN);
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The editor gets the terminal and gives it back; what it saved is your version.
#[test]
fn edits_in_your_editor() {
    let world = World::with_settings();
    world.prints(&["befunde", "--batch", "codename"]);
    let mut terminal = Terminal::open(&world, "sed -i s/Nebelhorn/Nebelkerze/");
    terminal.wait_for("Klartext-Secrets");
    assert!(terminal.is_raw());
    terminal.press("\t");
    terminal.wait_for("v1");
    terminal.press("e");
    terminal.wait_for("Nebelkerze");
    assert!(terminal.is_raw());
    terminal.press("q");
    terminal.ends();
}

/// Ctrl+C in the editor reaches Hansei too. It goes on and removes the file with the secrets.
#[test]
fn ctrl_c_in_your_editor() {
    let world = World::with_settings();
    world.prints(&["befunde", "--batch", "codename"]);
    let editor = world.script(
        "editor",
        "echo opened; while [ -e \"$1\" ]; do read x && exit 1; done",
    );
    let mut terminal = Terminal::open(&world, &editor);
    terminal.wait_for("Klartext-Secrets");
    terminal.press("\t");
    terminal.wait_for("v1");
    terminal.press("e");
    terminal.wait_for("opened\r\n");
    assert!(terminal.seen.contains(SHOW_CURSOR), "{:?}", terminal.seen);
    signal(terminal.child.id(), Signal::INT);
    terminal.press("\n");
    terminal.wait_for("exit status: 1");
    let files = fs::read_dir(world.path("")).unwrap().flatten();
    let mut names = files.map(|file| file.file_name().into_string().unwrap());
    assert!(!names.any(|name| name.starts_with("hansei-")));
    terminal.press("q");
    terminal.ends();
}

/// A signal ends it like a key does.
#[test]
fn a_signal_gives_the_terminal_back() {
    for end in [Signal::TERM, Signal::INT] {
        let world = World::with_settings();
        let mut terminal = Terminal::open(&world, "true");
        terminal.wait_for("HANSEI");
        signal(terminal.child.id(), end);
        terminal.ends();
    }
}
