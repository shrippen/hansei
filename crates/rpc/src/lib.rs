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

pub use client::Client;
pub use hansei_wire::socket_path;
pub use server::{Error, Server};

/// The protocol version the "hello" method reports.
pub const VERSION: u32 = 1;
