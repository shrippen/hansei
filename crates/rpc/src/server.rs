use std::collections::HashMap;
use std::fs::{self, Permissions};
use std::io::{self, BufReader};
use std::net::Shutdown;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use hansei_service::{Api, Unsubscribe};
use serde_json::{Value, json};

use crate::methods::handler;
use hansei_wire::{Code, Failure, JSON_RPC, Message, SUBSCRIBE, Writer, read_line};

/// Only the owner may use the socket.
const SOCKET_MODE: u32 = 0o600;
const PRIVATE_DIR: u32 = 0o700;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("rpc: a daemon is already listening on {}", .0.display())]
    Taken(PathBuf),
    #[error("rpc: {0}")]
    Io(#[from] io::Error),
}

/// Creates the socket in place of a stale one. It gets its mode in a private folder first, so
/// nobody else can connect before. Not with umask: that would also take the rights of folders
/// and files other threads create meanwhile.
fn bind(path: &Path) -> io::Result<UnixListener> {
    let dir = tempfile::Builder::new()
        .prefix(".h") // short: the path of a socket has at most 107 bytes
        .permissions(Permissions::from_mode(PRIVATE_DIR))
        .tempdir_in(path.parent().unwrap_or(path))?;
    let fresh = dir.path().join("s");
    let listener = UnixListener::bind(&fresh)?;
    fs::set_permissions(&fresh, Permissions::from_mode(SOCKET_MODE))?;
    fs::rename(&fresh, path)?;
    Ok(listener)
}

/// Which file lies at a path: device and inode.
fn file_id(path: &Path) -> Option<(u64, u64)> {
    let meta = fs::symlink_metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

/// Who is connected.
struct Clients {
    streams: HashMap<u64, UnixStream>,
    last_id: u64,
    /// When the last client left.
    left: Instant,
    is_closed: bool,
}

struct Shared {
    api: Arc<dyn Api>,
    listener: UnixListener,
    path: PathBuf,
    /// Which file the socket is, to remove only the own one.
    file: Option<(u64, u64)>,
    clients: Mutex<Clients>,
}

/// Serves one API on a Unix socket. A clone is another handle on the same server.
#[derive(Clone)]
pub struct Server(Arc<Shared>);

impl Server {
    /// Creates the socket, in place of a stale one.
    pub fn listen(api: Arc<dyn Api>, path: &Path) -> Result<Self, Error> {
        if UnixStream::connect(path).is_ok() {
            return Err(Error::Taken(path.to_owned()));
        }
        let listener = bind(path)?;
        Ok(Self(Arc::new(Shared {
            api,
            listener,
            path: path.to_owned(),
            file: file_id(path),
            clients: Mutex::new(Clients {
                streams: HashMap::new(),
                last_id: 0,
                left: Instant::now(),
                is_closed: false,
            }),
        })))
    }

    /// Accepts clients until [`Server::close`].
    pub fn serve(&self) -> Result<(), Error> {
        loop {
            let accepted = self.0.listener.accept();
            let Some((id, stream)) = self.admit(accepted)? else {
                return Ok(());
            };
            let server = self.clone();
            thread::spawn(move || {
                server.handle(stream);
                let mut clients = server.clients();
                clients.streams.remove(&id);
                clients.left = Instant::now();
            });
        }
    }

    /// Takes a new client on; None once the server is closed.
    fn admit(
        &self,
        accepted: io::Result<(UnixStream, std::os::unix::net::SocketAddr)>,
    ) -> Result<Option<(u64, UnixStream)>, Error> {
        let mut clients = self.clients();
        if clients.is_closed {
            return Ok(None);
        }
        let (stream, _) = accepted?;
        clients.last_id += 1;
        let id = clients.last_id;
        clients.streams.insert(id, stream.try_clone()?);
        Ok(Some((id, stream)))
    }

    /// Stops accepting, removes the socket and lets the clients go.
    pub fn close(&self) {
        {
            let mut clients = self.clients();
            if clients.is_closed {
                return;
            }
            clients.is_closed = true;
            for stream in clients.streams.values() {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
        // Ends a waiting `accept`, wherever the socket is by now.
        let _ = rustix::net::shutdown(&self.0.listener, rustix::net::Shutdown::Both);
        if file_id(&self.0.path) == self.0.file {
            let _ = fs::remove_file(&self.0.path);
        }
    }

    /// How long no client has been connected.
    #[must_use]
    pub fn idle(&self) -> Duration {
        let clients = self.clients();
        if clients.streams.is_empty() {
            clients.left.elapsed()
        } else {
            Duration::ZERO
        }
    }

    fn clients(&self) -> MutexGuard<'_, Clients> {
        let clients = self.0.clients.lock();
        clients.unwrap_or_else(PoisonError::into_inner)
    }

    /// Answers one client until it leaves.
    fn handle(&self, stream: UnixStream) {
        let Ok(writing) = stream.try_clone() else {
            return;
        };
        let writer = Arc::new(Writer::new(writing));
        let mut lines = BufReader::new(stream);
        let mut subscription: Option<Unsubscribe> = None;
        while let Some(line) = read_line(&mut lines) {
            let request: Message = match serde_json::from_slice(&line) {
                Ok(request) => request,
                Err(error) => {
                    let failure = Failure::new(Code::Parse, error.to_string());
                    let _ = writer.send(&Message::answer(None, Err(failure)));
                    continue;
                }
            };
            if request.method == SUBSCRIBE {
                subscription.get_or_insert_with(|| self.stream(&writer));
                let _ = writer.send(&Message::answer(request.id, Ok(json!({ "ok": true }))));
                continue;
            }

            // Each call on its own, so a slow one (e.g. findings) does not hold up the next.
            let (server, writer) = (self.clone(), Arc::clone(&writer));
            thread::spawn(move || {
                let id = request.id.clone();
                let answer = server.call(request);
                if id.is_some() {
                    let _ = writer.send(&Message::answer(id, answer));
                }
            });
        }
    }

    /// Forwards the events of the service to a client.
    fn stream(&self, writer: &Arc<Writer>) -> Unsubscribe {
        let (events, stop) = self.0.api.subscribe();
        let writer = Arc::clone(writer);
        thread::spawn(move || {
            for event in events {
                let Ok(event) = serde_json::to_value(event) else {
                    continue;
                };
                if writer.send(&Message::event(event)).is_err() {
                    return;
                }
            }
        });
        stop
    }

    fn call(&self, request: Message) -> Result<Value, Failure> {
        if request.jsonrpc != JSON_RPC || request.method.is_empty() {
            return Err(Failure::new(Code::Invalid, "invalid request"));
        }
        let Some(handler) = handler(&request.method) else {
            let text = format!("unknown method {}", request.method);
            return Err(Failure::new(Code::Method, text));
        };
        let params = request.params.unwrap_or_default();
        // A defect in one call must not leave the client waiting.
        catch_unwind(AssertUnwindSafe(|| handler(self.0.api.as_ref(), params)))
            .unwrap_or_else(|_| Err(Failure::new(Code::Internal, "internal error")))
    }
}
