//! The messages on the socket of the daemon and where it is, without the service behind it: the
//! KDE app needs nothing else from the core.

use std::env;
use std::io::{self, BufRead, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const JSON_RPC: &str = "2.0";
pub const EVENT: &str = "event";
pub const SUBSCRIBE: &str = "subscribe";
/// A longer line ends the connection.
const MAX_MESSAGE: u64 = 64 << 20;

/// The error codes of JSON-RPC 2.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    Parse = -32700,
    Invalid = -32600,
    Method = -32601,
    Params = -32602,
    /// An error of the application, its message is shown to people.
    Internal = -32000,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl Failure {
    pub fn new(code: Code, message: impl Into<String>) -> Self {
        Self {
            code: code as i32,
            message: message.into(),
        }
    }
}

/// Any message: a request, an answer or a notification.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Message {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    /// Some(Null) is an answer without content, e.g. a dismissed suggestion.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
}

impl Message {
    pub fn request(id: u64, method: &str, params: Value) -> Self {
        Self {
            jsonrpc: JSON_RPC.to_owned(),
            id: Some(id.into()),
            method: method.to_owned(),
            params: Some(params),
            ..Self::default()
        }
    }

    pub fn answer(id: Option<Value>, answer: Result<Value, Failure>) -> Self {
        let (result, error) = match answer {
            Ok(result) => (Some(result), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            jsonrpc: JSON_RPC.to_owned(),
            id,
            result,
            error,
            ..Self::default()
        }
    }

    pub fn event(event: Value) -> Self {
        Self {
            jsonrpc: JSON_RPC.to_owned(),
            method: EVENT.to_owned(),
            params: Some(event),
            ..Self::default()
        }
    }
}

fn present<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(source).map(Some)
}

/// The writing end, shared by answers and events.
pub struct Writer(Mutex<UnixStream>);

impl Writer {
    pub fn new(stream: UnixStream) -> Self {
        Self(Mutex::new(stream))
    }

    pub fn send(&self, message: &Message) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        let mut stream = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        stream.write_all(&line)
    }
}

/// The next line without its end, None once the connection is over.
pub fn read_line(from: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    from.take(MAX_MESSAGE).read_until(b'\n', &mut line).ok()?;
    if line.pop() != Some(b'\n') {
        return None;
    }
    Some(line)
}

const SOCKET_VAR: &str = "HANSEI_SOCKET";
const RUNTIME_VAR: &str = "XDG_RUNTIME_DIR";
const SOCKET_NAME: &str = "hansei.sock";

/// `$HANSEI_SOCKET` or `$XDG_RUNTIME_DIR/hansei.sock`.
pub fn socket_path() -> PathBuf {
    let given = |name| env::var_os(name).filter(|value| !value.is_empty());
    if let Some(path) = given(SOCKET_VAR) {
        return path.into();
    }
    given(RUNTIME_VAR)
        .map_or_else(env::temp_dir, PathBuf::from)
        .join(SOCKET_NAME)
}
