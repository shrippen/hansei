//! The connection to the daemon, without Qt. It starts the daemon when none answers and can
//! write the first settings (`hansei init`).
//!
//! ```text
//! QML ── order ──▶ thread of the link ──▶ socket ──▶ hansei daemon
//! QML ◀── news ─── thread of the link ◀── thread that reads the socket
//! ```

use std::collections::HashSet;
use std::env;
use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use hansei_wire::{EVENT, Message, SUBSCRIBE, Writer, read_line};
use serde_json::{Value, json};

const RETRY: Duration = Duration::from_millis(250);
/// 15 s for the daemon to come up.
const MAX_ATTEMPTS: u32 = 60;
const DAEMON_IDLE: &str = "15m";
const PROGRAM: &str = "hansei";
const PROGRAM_VAR: &str = "HANSEI_BIN";
/// The ID of the subscription; calls count from 1.
const SUBSCRIPTION: u64 = 0;

/// Why there is no connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    None,
    /// No settings yet.
    Setup,
    NoAnswer,
    NoProgram,
    NoStart,
}

/// What the link tells the app.
#[derive(Debug, PartialEq)]
pub enum News {
    Connected,
    Disconnected,
    /// With the program or message it is about.
    Trouble(Trouble, String),
    /// The result as JSON, or the message of an error.
    Answer(u64, Result<String, String>),
    /// The connection ended before the answer came.
    Dropped(u64),
    Event(Value),
}

/// Where the link looks.
#[derive(Debug, Clone)]
pub struct Places {
    pub socket: PathBuf,
    pub settings: PathBuf,
    pub program: PathBuf,
}

impl Places {
    pub fn of_this_user() -> Self {
        Self {
            socket: hansei_wire::socket_path(),
            settings: hansei_config::default_path(),
            program: program(),
        }
    }
}

/// `$HANSEI_BIN`, next to this app, or the one in the PATH.
fn program() -> PathBuf {
    if let Some(given) = env::var_os(PROGRAM_VAR).filter(|path| !path.is_empty()) {
        return given.into();
    }
    let beside = env::current_exe().ok();
    let beside = beside.map(|app| app.with_file_name(PROGRAM));
    beside
        .filter(|path| path.is_file())
        .unwrap_or_else(|| PROGRAM.into())
}

/// The first settings.
#[derive(Debug)]
pub struct Setup {
    pub vault: String,
    pub allow: Vec<String>,
    pub block: Vec<String>,
}

enum Order {
    Start,
    Call(Box<Message>),
    Setup(Setup),
    /// From the socket.
    Line(Vec<u8>),
    Gone,
}

/// Gives orders to the thread of the link; it ends with the app.
#[derive(Debug, Clone)]
pub struct Link(Sender<Order>);

impl Link {
    pub fn new(places: Places, tell: impl Fn(News) + Send + 'static) -> Self {
        let (orders, inbox) = channel();
        let worker = Worker {
            places,
            tell: Box::new(tell),
            orders: orders.clone(),
            writer: None,
            queue: Vec::new(),
            waiting: HashSet::new(),
            search: Search::default(),
        };
        thread::spawn(move || worker.run(&inbox));
        Self(orders)
    }

    /// Connects; starts a daemon if none answers.
    pub fn start(&self) {
        self.give(Order::Start);
    }

    /// Calls a method; without a connection it waits for one. `params` is JSON.
    pub fn call(&self, id: u64, method: &str, params: &str) {
        let params = serde_json::from_str(params).unwrap_or_else(|_| json!({}));
        let call = Message::request(id, method, params);
        self.give(Order::Call(Box::new(call)));
    }

    pub fn setup(&self, setup: Setup) {
        self.give(Order::Setup(setup));
    }

    fn give(&self, order: Order) {
        let _ = self.0.send(order); // the thread lives as long as the app
    }
}

/// The search for a daemon that answers.
#[derive(Default)]
struct Search {
    is_on: bool,
    attempts: u32,
    has_launched: bool,
    /// The app knows already why no daemon answers; another one may still come up.
    has_reason: bool,
}

struct Worker {
    places: Places,
    tell: Box<dyn Fn(News) + Send>,
    orders: Sender<Order>,
    /// None without a connection.
    writer: Option<Writer>,
    /// Calls that wait for a connection.
    queue: Vec<Message>,
    /// Calls that wait for their answer.
    waiting: HashSet<u64>,
    search: Search,
}

impl Worker {
    fn run(mut self, inbox: &Receiver<Order>) {
        loop {
            let order = if self.search.is_on {
                inbox.recv_timeout(RETRY)
            } else {
                inbox.recv().map_err(RecvTimeoutError::from)
            };
            match order {
                Ok(Order::Start) => self.start(),
                Ok(Order::Call(call)) => self.call(*call),
                Ok(Order::Setup(setup)) => self.setup(&setup),
                Ok(Order::Line(line)) => self.read(&line),
                Ok(Order::Gone) => self.lose(),
                Err(RecvTimeoutError::Timeout) => self.connect(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn tell(&self, news: News) {
        (self.tell)(news);
    }

    fn start(&mut self) {
        if self.writer.is_some() {
            return;
        }
        self.search = Search {
            is_on: true,
            ..Search::default()
        };
        self.connect();
    }

    fn connect(&mut self) {
        let Ok(writer) = self.dial() else {
            self.look_further();
            return;
        };
        self.writer = Some(writer);
        self.search.is_on = false;
        self.tell(News::Trouble(Trouble::None, String::new()));
        self.tell(News::Connected);
        self.send(&Message::request(SUBSCRIPTION, SUBSCRIBE, json!({})));
        for call in std::mem::take(&mut self.queue) {
            self.call(call);
        }
    }

    fn dial(&self) -> io::Result<Writer> {
        let stream = UnixStream::connect(&self.places.socket)?;
        let reading = stream.try_clone()?;
        let orders = self.orders.clone();
        thread::spawn(move || {
            let mut lines = BufReader::new(reading);
            while let Some(line) = read_line(&mut lines) {
                let _ = orders.send(Order::Line(line));
            }
            let _ = orders.send(Order::Gone);
        });
        Ok(Writer::new(stream))
    }

    /// No daemon: starts one, once, then keeps trying for a while.
    fn look_further(&mut self) {
        if !self.search.has_launched {
            self.search.has_launched = true;
            if let Err((trouble, about)) = self.launch() {
                self.search.is_on = trouble != Trouble::Setup;
                self.search.has_reason = true;
                self.tell(News::Trouble(trouble, about));
                return;
            }
        }
        self.search.attempts += 1;
        if self.search.attempts >= MAX_ATTEMPTS {
            self.search.is_on = false;
            if !self.search.has_reason {
                self.tell(News::Trouble(Trouble::NoAnswer, String::new()));
            }
        }
    }

    /// The daemon goes on when the window closes, so AI tasks do too; idle, it ends itself.
    fn launch(&self) -> Result<(), (Trouble, String)> {
        if !self.places.settings.exists() {
            return Err((Trouble::Setup, String::new()));
        }
        let program = &self.places.program;
        let daemon = Command::new(program)
            .args(["daemon", "--idle", DAEMON_IDLE])
            .stdin(Stdio::null())
            .process_group(0)
            .spawn();
        let mut daemon = daemon.map_err(|error| why_not(program, &error))?;
        thread::spawn(move || daemon.wait()); // or it stays as a zombie
        Ok(())
    }

    fn setup(&mut self, setup: &Setup) {
        let init = Command::new(&self.places.program)
            .args(["init", "--vault", &setup.vault])
            .args(["--allow", &setup.allow.join(",")])
            .args(["--block", &setup.block.join(",")])
            .stdin(Stdio::null())
            .output();
        let (trouble, about) = match init {
            Ok(done) if done.status.success() => {
                self.start();
                return;
            }
            Ok(done) => {
                let message = String::from_utf8_lossy(&done.stderr);
                (Trouble::Setup, message.trim().to_owned())
            }
            Err(error) => why_not(&self.places.program, &error),
        };
        self.tell(News::Trouble(trouble, about));
    }

    fn call(&mut self, call: Message) {
        if self.writer.is_none() {
            self.queue.push(call);
            if !self.search.is_on {
                self.start();
            }
            return;
        }
        self.waiting.extend(id_of(&call));
        self.send(&call);
    }

    fn send(&self, message: &Message) {
        if let Some(writer) = &self.writer {
            let _ = writer.send(message); // the thread that reads notices the end
        }
    }

    fn read(&mut self, line: &[u8]) {
        let Ok(message) = serde_json::from_slice::<Message>(line) else {
            return;
        };
        if message.method == EVENT {
            self.tell(News::Event(message.params.unwrap_or_default()));
            return;
        }
        let Some(id) = id_of(&message).filter(|id| self.waiting.remove(id)) else {
            return;
        };
        let answer = match message.error {
            Some(failure) => Err(failure.message),
            None => Ok(message.result.unwrap_or_default().to_string()),
        };
        self.tell(News::Answer(id, answer));
    }

    /// Waiting calls end, so the app does not hang; then it connects again, as the daemon may
    /// have been restarted.
    fn lose(&mut self) {
        self.writer = None;
        for id in std::mem::take(&mut self.waiting) {
            self.tell(News::Dropped(id));
        }
        self.tell(News::Disconnected);
        self.search = Search {
            is_on: true,
            ..Search::default()
        };
    }
}

fn id_of(message: &Message) -> Option<u64> {
    message.id.as_ref().and_then(Value::as_u64)
}

fn why_not(program: &Path, error: &io::Error) -> (Trouble, String) {
    if error.kind() == io::ErrorKind::NotFound && program == Path::new(PROGRAM) {
        return (Trouble::NoProgram, String::new());
    }
    (Trouble::NoStart, program.display().to_string())
}

#[cfg(test)]
mod tests {
    use std::fs::{self, Permissions};
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::time::Instant;

    use tempfile::TempDir;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);
    const POLL: Duration = Duration::from_millis(5);

    struct World {
        dir: TempDir,
        link: Link,
        news: Receiver<News>,
    }

    impl World {
        /// With settings and a program that notes how it was called.
        fn new(script: &str) -> Self {
            let world = Self::without_settings(script);
            fs::write(world.dir.path().join("config.yaml"), "").unwrap();
            world
        }

        fn without_settings(script: &str) -> Self {
            let dir = tempfile::tempdir().unwrap();
            let program = dir.path().join("hansei");
            let script = format!("#!/bin/sh\necho \"$@\" >> \"$0.args\"\n{script}\n");
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, Permissions::from_mode(0o700)).unwrap();
            Self::at(dir, program)
        }

        fn at(dir: TempDir, program: PathBuf) -> Self {
            let places = Places {
                socket: dir.path().join("s"),
                settings: dir.path().join("config.yaml"),
                program,
            };
            let (sender, news) = channel();
            let link = Link::new(places, move |news| {
                let _ = sender.send(news);
            });
            Self { dir, link, news }
        }

        fn listen(&self) -> UnixListener {
            let socket = self.dir.path().join("s");
            let _ = fs::remove_file(&socket);
            UnixListener::bind(socket).unwrap()
        }

        fn next(&self) -> News {
            self.news.recv_timeout(PATIENCE).unwrap()
        }

        fn expect_connected(&self) {
            assert_eq!(self.next(), News::Trouble(Trouble::None, String::new()));
            assert_eq!(self.next(), News::Connected);
        }

        /// The calls of the program, once there are any.
        fn program_calls(&self) -> String {
            let path = self.dir.path().join("hansei.args");
            let deadline = Instant::now() + PATIENCE;
            loop {
                let calls = fs::read_to_string(&path).unwrap_or_default();
                if calls.ends_with('\n') || Instant::now() > deadline {
                    return calls;
                }
                thread::sleep(POLL);
            }
        }
    }

    /// The daemon's end of a connection.
    struct Daemon(BufReader<UnixStream>);

    impl Daemon {
        fn accept(listener: &UnixListener) -> Self {
            listener.set_nonblocking(true).unwrap();
            let deadline = Instant::now() + PATIENCE;
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(_) if Instant::now() < deadline => thread::sleep(POLL),
                    Err(error) => panic!("the app does not connect: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            let mut daemon = Self(BufReader::new(stream));
            assert_eq!(daemon.asked(), (0, SUBSCRIBE.to_owned(), json!({})));
            daemon
        }

        fn asked(&mut self) -> (u64, String, Value) {
            let line = read_line(&mut self.0).unwrap();
            let call: Message = serde_json::from_slice(&line).unwrap();
            (id_of(&call).unwrap(), call.method, call.params.unwrap())
        }

        fn say(&mut self, line: &str) {
            writeln!(self.0.get_mut(), "{line}").unwrap();
        }
    }

    #[test]
    fn calls_and_events() {
        let world = World::new("");
        let listener = world.listen();
        world.link.call(1, "batch", r#"{"id":"b"}"#); // connects by itself
        let mut daemon = Daemon::accept(&listener);
        world.expect_connected();
        assert_eq!(daemon.asked(), (1, "batch".into(), json!({"id": "b"})));
        world.link.call(2, "status", "{}");
        assert_eq!(daemon.asked().0, 2);

        daemon.say(r#"{"id":0,"result":true}"#);
        daemon.say("no JSON");
        daemon.say(r#"{"method":"event","params":{"kind":"toast","text":"ß"}}"#);
        daemon.say(r#"{"id":2,"error":{"code":-32000,"message":"geht nicht"}}"#);
        daemon.say(r#"{"id":1,"result":{"b":1,"a":null}}"#);
        let event = json!({"kind": "toast", "text": "ß"});
        assert_eq!(world.next(), News::Event(event));
        assert_eq!(world.next(), News::Answer(2, Err("geht nicht".into())));
        let News::Answer(1, Ok(result)) = world.next() else {
            panic!("no answer");
        };
        let result: Value = serde_json::from_str(&result).unwrap();
        assert_eq!(result, json!({"a": null, "b": 1}));
    }

    /// A call the daemon took with it ends; the next one waits for the next daemon.
    #[test]
    fn daemon_restarts() {
        let world = World::new("");
        let listener = world.listen();
        world.link.start();
        let mut daemon = Daemon::accept(&listener);
        world.expect_connected();
        world.link.call(1, "accept", "{}");
        daemon.asked();
        drop((daemon, listener));
        assert_eq!(world.next(), News::Dropped(1));
        assert_eq!(world.next(), News::Disconnected);

        world.link.call(2, "status", "{}");
        let mut daemon = Daemon::accept(&world.listen());
        world.expect_connected();
        assert_eq!(daemon.asked().0, 2);
    }

    /// Several calls without a daemon start one, not one each.
    #[test]
    fn starts_one_daemon() {
        let world = World::new("");
        for id in 1..=3 {
            world.link.call(id, "status", "{}");
        }
        assert_eq!(world.program_calls(), "daemon --idle 15m\n");
        let mut daemon = Daemon::accept(&world.listen());
        for id in 1..=3 {
            assert_eq!(daemon.asked().0, id);
        }
        assert_eq!(world.program_calls(), "daemon --idle 15m\n");
    }

    #[test]
    fn first_settings() {
        let world = World::without_settings("echo 'kein Tresor' >&2; exit 1");
        world.link.start();
        let trouble = |about: &str| News::Trouble(Trouble::Setup, about.to_owned());
        assert_eq!(world.next(), trouble(""));
        world.link.setup(Setup {
            vault: "/tmp/mein tresor".into(),
            allow: vec!["IT".into(), "Neu".into()],
            block: vec![],
        });
        assert_eq!(world.next(), trouble("kein Tresor"));
        let calls = world.program_calls();
        assert_eq!(
            calls,
            "init --vault /tmp/mein tresor --allow IT,Neu --block \n"
        );

        let world = World::without_settings("[ \"$1\" = init ] && : > \"${0%/*}/config.yaml\"");
        let listener = world.listen();
        world.link.setup(Setup {
            vault: "/v".into(),
            allow: vec![],
            block: vec![],
        });
        Daemon::accept(&listener);
        world.expect_connected();
    }

    #[test]
    fn says_why_it_cannot_start() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("config.yaml"), "").unwrap();
        let world = World::at(dir, "/nowhere/hansei".into());
        world.link.start();
        let why = News::Trouble(Trouble::NoStart, "/nowhere/hansei".into());
        assert_eq!(world.next(), why);

        // A daemon may come up all the same, e.g. one that systemd starts.
        Daemon::accept(&world.listen());
        world.expect_connected();

        let missing = io::Error::from(io::ErrorKind::NotFound);
        let why = why_not(Path::new(PROGRAM), &missing);
        assert_eq!(why, (Trouble::NoProgram, String::new()));
    }
}
