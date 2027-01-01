//! The service over JSON-RPC 2.0 on a Unix socket, one JSON object per line. Clients call
//! methods; after "subscribe" the server also pushes "event" notifications.
//!
//! ```text
//! → {"jsonrpc":"2.0","id":7,"method":"decide","params":{"id":"…","path":"IT/x.md","hunk":"h1a2…","decision":"accepted"}}
//! ← {"jsonrpc":"2.0","id":7,"result":{"written":true,…}}
//! ← {"jsonrpc":"2.0","method":"event","params":{"kind":"batch","batch":"…"}}
//! ```

mod client;
mod methods;
mod server;
#[cfg(test)]
mod tests;
mod wire;

use std::env;
use std::path::PathBuf;

pub use client::Client;
pub use server::{Error, Server};

/// The protocol version the "hello" method reports.
pub const VERSION: u32 = 1;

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
