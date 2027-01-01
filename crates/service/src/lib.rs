//! The single entry point for everything Hansei does. The terminal interface calls it
//! in-process; the daemon exposes the same calls over JSON-RPC to the KDE app and scripts.
//!
//! ```text
//! TUI ─┐                 ┌─ vault (read/write in scope) ─ journal (undo)
//! RPC ─┴─▶ Service ──────┼─ batch store (proposals, decisions, thread)
//!                        ├─ rules (checks without AI, rulebooks)
//!                        └─ agent ─ llm provider (Claude, OpenAI-compatible)
//! ```

mod andon;
mod andon_state;
mod andon_task;
mod api;
mod calls;
mod costs;
mod error;
mod events;
mod feedback;
mod findings;
mod flow;
mod home;
mod import;
mod masks;
mod own;
mod providers;
mod reasons;
mod review;
mod runs;
mod service;
mod settings;
mod suggestion;
mod tasks;
#[cfg(test)]
mod tests;
mod undo;
mod update;
mod views;
mod write;

pub use api::{Api, Freshness, Layout, Secrets, Unsubscribe, Verdict};
pub use error::Error;
pub use providers::{Factory, default_provider};
pub use service::{Clock, Options, Service};
pub use views::*;

type Result<T, E = Error> = std::result::Result<T, E>;
