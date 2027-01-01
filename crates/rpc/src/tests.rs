use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hansei_batch::Decision;
use hansei_diff::Mode;
use hansei_secrets::Memory;
use hansei_service::{Api, EventKind, Freshness, Layout, Options, Secrets, Service};
use hansei_testvault::TestVault;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::wire::Code;
use crate::{Client, Error, Server};

const PATIENCE: Duration = Duration::from_secs(5);
const SPLIT: Layout = Layout {
    mode: Mode::Split,
    context: 3,
};

/// A daemon on a test vault.
struct Daemon {
    service: Service,
    server: Server,
    serving: Option<JoinHandle<Result<(), Error>>>,
    socket: PathBuf,
    _vault: TestVault,
    _dir: TempDir,
}

impl Daemon {
    fn start() -> Self {
        let vault = hansei_testvault::new();
        let dir = tempfile::tempdir().unwrap();
        let options = Options {
            data_dir: dir.path().join("data"),
            lang: "de".into(),
            keys: Box::new(Memory::default()),
            ..Options::default()
        };
        let service = Service::open(vault.config.clone(), options).unwrap();
        let socket = dir.path().join("h.sock");
        let server = Server::listen(Arc::new(service.clone()), &socket).unwrap();
        let serving = server.clone();
        Self {
            service,
            server,
            serving: Some(thread::spawn(move || serving.serve())),
            socket,
            _vault: vault,
            _dir: dir,
        }
    }

    fn dial(&self) -> Client {
        Client::dial(&self.socket).unwrap()
    }

    /// Sends one line as it is and returns the answer.
    fn raw(&self, line: &str) -> Value {
        let mut stream = UnixStream::connect(&self.socket).unwrap();
        writeln!(stream, "{line}").unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).unwrap();
        serde_json::from_str(&answer).unwrap()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.server.close();
        let _ = self.serving.take().unwrap().join();
        self.service.close();
    }
}

#[test]
fn makes_a_round_trip() {
    let daemon = Daemon::start();
    let client = daemon.dial();
    let status = client.status().unwrap();
    assert_eq!((status.notes, status.lang.as_str()), (7, "de"));
    let (events, _stop) = client.subscribe();

    let batch = client.finding_batch("codename", "").unwrap();
    assert_eq!(batch.files.len(), 2);
    let event = events.recv_timeout(PATIENCE).unwrap();
    assert_eq!(event.kind, EventKind::Batch);

    let path = &batch.files[0].path;
    let file = client
        .file(&batch.id, path, SPLIT, Secrets::Masked)
        .unwrap();
    assert_eq!(file.hunks.len(), 1);
    let hunk = &file.hunks[0].id;
    let result = client.decide(&batch.id, path, hunk, Decision::Accepted, "");
    assert!(result.unwrap().written);
    assert!(client.batch("nope").is_err());
    assert!(client.call("nope", ()).is_err());
}

/// What the client reads is what the service said, for every view.
#[test]
fn keeps_every_view() {
    let daemon = Daemon::start();
    let (near, far) = (&daemon.service, daemon.dial());
    let id = near.finding_batch("codename", "").unwrap().id;

    assert_eq!(near.home().unwrap(), far.home().unwrap());
    assert_eq!(near.settings().unwrap(), far.settings().unwrap());
    assert_eq!(near.batches().unwrap(), far.batches().unwrap());
    assert_eq!(near.batch(&id).unwrap(), far.batch(&id).unwrap());
    let cached = Freshness::Cached;
    assert_eq!(
        near.findings(cached).unwrap(),
        far.findings(cached).unwrap()
    );
    assert_eq!(far.import().unwrap(), 0);
}

/// A lost connection is an error, not an empty vault.
#[test]
fn reports_a_lost_connection() {
    let daemon = Daemon::start();
    let client = daemon.dial();
    client.close();

    assert!(client.status().is_err());
    assert!(client.home().is_err());
    assert!(client.findings(Freshness::Cached).is_err());
    assert!(client.batches().is_err());
    assert!(client.journal(1).is_err());
    assert!(client.settings().is_err());
    assert!(client.cancel("x").is_err());
    let check = client.check_provider("claude");
    assert!(!check.ok && !check.message.is_empty());
}

/// Closing lets connected clients go, ends `serve` and removes the socket.
#[test]
fn closes_with_clients() {
    let mut daemon = Daemon::start();
    let client = daemon.dial();
    client.status().unwrap();
    let (events, _stop) = client.subscribe();
    assert_eq!(daemon.server.idle(), Duration::ZERO);

    daemon.server.close();
    daemon.serving.take().unwrap().join().unwrap().unwrap();
    daemon.serving = Some(thread::spawn(|| Ok(())));
    assert!(client.status().is_err());
    assert!(events.recv_timeout(PATIENCE).is_err());
    assert!(!daemon.socket.exists());
}

/// Creating the socket leaves the rights of what other threads create alone.
#[test]
fn leaves_other_files_alone() {
    let dir = tempfile::tempdir().unwrap();
    let busy = Arc::new(AtomicBool::new(true));
    let (root, running) = (dir.path().to_owned(), Arc::clone(&busy));
    let writing = thread::spawn(move || {
        for n in 0.. {
            if !running.load(Ordering::SeqCst) {
                return true;
            }
            if fs::create_dir_all(root.join(format!("{n}/below"))).is_err() {
                return false;
            }
        }
        true
    });
    let daemon = Daemon::start();
    for n in 0..200 {
        let socket = dir.path().join(format!("{n}.sock"));
        let server = Server::listen(Arc::new(daemon.service.clone()), &socket).unwrap();
        server.close();
    }
    busy.store(false, Ordering::SeqCst);
    assert!(writing.join().unwrap());
}

#[test]
fn guards_the_socket() {
    let daemon = Daemon::start();
    let mode = daemon.socket.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let second = Server::listen(Arc::new(daemon.service.clone()), &daemon.socket);
    assert!(matches!(second, Err(Error::Taken(_))));
}

/// QML sends null for what is not set.
#[test]
fn reads_null_as_not_set() {
    let daemon = Daemon::start();
    let client = daemon.dial();
    let id = client.finding_batch("codename", "").unwrap().id;
    let path = client.batch(&id).unwrap().first;

    let params = json!({ "id": id, "path": path, "mode": null, "context": null, "reveal": null });
    assert_eq!(client.call("file", params).unwrap()["mode"], "split");
    assert!(client.call("journal", ()).is_ok());
    assert!(client.call("findings", Value::Null).is_ok());
}

#[test]
fn names_what_is_wrong() {
    let daemon = Daemon::start();
    let code = |line: &str| daemon.raw(line)["error"]["code"].clone();

    assert_eq!(code("{"), Code::Parse as i32);
    assert_eq!(code(r#"{"id":1,"method":"status"}"#), Code::Invalid as i32);
    let call = |method: &str, params: &str| {
        format!(r#"{{"jsonrpc":"2.0","id":"a","method":"{method}","params":{params}}}"#)
    };
    assert_eq!(code(&call("nope", "{}")), Code::Method as i32);
    assert_eq!(
        code(&call("journal", r#"{"limit":"x"}"#)),
        Code::Params as i32
    );
    // Without a decision nothing is decided.
    assert_eq!(code(&call("decideFile", "{}")), Code::Params as i32);
    assert_eq!(code(&call("batch", "{}")), Code::Internal as i32);
    assert_eq!(daemon.raw(&call("hello", "null"))["result"]["protocol"], 1);
    assert_eq!(daemon.raw(&call("hello", "null"))["id"], "a");
}

/// Closing ends `serve` even if the socket is gone from its place or belongs to another
/// server, whose socket stays.
#[test]
fn closes_without_its_socket() {
    for is_replaced in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let daemon = Daemon::start();
        let socket = dir.path().join("x.sock");
        let listen = || Server::listen(Arc::new(daemon.service.clone()), &socket).unwrap();
        let server = listen();
        fs::remove_file(&socket).unwrap();
        let other = is_replaced.then(listen);

        let (sender, ended) = channel();
        let serving = server.clone();
        thread::spawn(move || sender.send(serving.serve().is_ok()));
        thread::sleep(Duration::from_millis(50)); // until it waits for a client
        server.close();
        assert_eq!(ended.recv_timeout(PATIENCE), Ok(true), "{is_replaced}");
        assert_eq!(socket.exists(), is_replaced);
        drop(other);
    }
}

/// Only the socket is created; what lies beside it stays.
#[test]
fn keeps_its_neighbours() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start();
    let kept = dir.path().join("h.new/keep.txt");
    fs::create_dir(kept.parent().unwrap()).unwrap();
    fs::write(&kept, "x").unwrap();
    let socket = dir.path().join("h.sock");
    Server::listen(Arc::new(daemon.service.clone()), &socket)
        .unwrap()
        .close();
    assert!(kept.exists());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
