//! Talks to Andon, the homelab dashboard that compares the documentation in the vault with
//! the compose files. It answers what is missing or outdated and hears how far Hansei is;
//! it never sees a note.
//!
//! ```text
//! GET <url>/api/docs   {"complete": true, "findings": [{"id": "docs.missing:regis/kometa", …}]}
//! POST <webhook>       {"state": {"review": 2, …, "claimed": ["docs.missing:regis/kometa"]}}
//! ```

use std::io::Read;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use ureq::http::{Response, StatusCode, header};
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body};

#[cfg(test)]
mod tests;

const DOCS_PATH: &str = "/api/docs";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_ANSWER: u64 = 8 << 20; // bytes; a hundred stacks are some ten KB
const BEARER: &str = "Bearer ";
const JSON_TYPE: &str = "application/json";

// Rules of the findings, as Andon names them.

/// A stack without a note.
pub const MISSING: &str = "docs.missing";
/// A note whose compose link leads nowhere.
pub const ORPHAN: &str = "docs.orphan";
/// A note marked deprecated, its stack still exists.
pub const DEPRECATED_LIVE: &str = "docs.deprecated_live";
/// Frontmatter that differs from the compose file.
pub const DRIFT: &str = "docs.drift";
/// A stack in the repo that does not run.
pub const NOT_DEPLOYED: &str = "docs.not_deployed";
/// A running stack no repo knows.
pub const UNKNOWN: &str = "docs.deployed_unknown";

/// The rules in display order.
pub const RULES: [&str; 6] = [
    MISSING,
    ORPHAN,
    DEPRECATED_LIVE,
    DRIFT,
    NOT_DEPLOYED,
    UNKNOWN,
];

/// No variant holds the token or an address: both the token and the webhook are secrets.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Andon does not accept the token.
    #[error("andon: token rejected")]
    Key,
    /// Andon does not know the webhook address, e.g. after a new one was made.
    #[error("andon: webhook address rejected")]
    Hook,
    #[error("andon: {0}")]
    Status(StatusCode),
    #[error("andon: unreadable answer: {0}")]
    Unreadable(String),
    #[error("andon: {0}")]
    Request(String),
}

/// Andon's answer. `complete` is false while Andon could not read every stack or note:
/// then a finding that is gone is not fixed.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Docs {
    #[serde(deserialize_with = "null_default")]
    pub complete: bool,
    #[serde(deserialize_with = "null_default")]
    pub findings: Vec<Finding>,
}

/// One stack or note to look at.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Finding {
    #[serde(deserialize_with = "null_default")]
    pub id: String,
    #[serde(deserialize_with = "null_default")]
    pub rule: String,
    #[serde(deserialize_with = "null_default")]
    pub host: String,
    #[serde(deserialize_with = "null_default")]
    pub stack: String,
    #[serde(deserialize_with = "null_default")]
    pub note: String,
    /// In the vault, "" without a note.
    #[serde(deserialize_with = "null_default")]
    pub path: String,
    /// The note's compose link.
    #[serde(deserialize_with = "null_default")]
    pub link: String,
    #[serde(deserialize_with = "null_default")]
    pub compose: String,
    #[serde(deserialize_with = "null_default")]
    pub services: Vec<Service>,
    #[serde(deserialize_with = "null_default")]
    pub changes: Vec<Change>,
}

/// A service of the compose file; Andon leaves out environment and labels.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Service {
    #[serde(deserialize_with = "null_default")]
    pub name: String,
    #[serde(deserialize_with = "null_default")]
    pub image: String,
    #[serde(deserialize_with = "null_default")]
    pub ports: Vec<String>,
}

/// A frontmatter field that differs: the note's value and the real one.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Change {
    #[serde(deserialize_with = "null_default")]
    pub field: String,
    #[serde(deserialize_with = "null_default")]
    pub old: String,
    #[serde(deserialize_with = "null_default")]
    pub new: String,
    /// compose or komodo
    #[serde(deserialize_with = "null_default")]
    pub from: String,
}

/// What Hansei tells Andon; each one replaces the last.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct State {
    /// Batches by column.
    pub review: u32,
    pub feedback: u32,
    pub done: u32,
    /// Share of notes that follow the rules, 0..1.
    pub conformity: f64,
    /// IDs of the findings open batches work on.
    pub claimed: Vec<String>,
}

#[derive(Serialize)]
struct HookBody<'a> {
    state: &'a State,
}

/// Reads the findings. The token travels in a header, so no error and no log shows it.
pub fn fetch(base: &str, token: &str) -> Result<Docs, Error> {
    let url = format!("{}{DOCS_PATH}", base.trim_end_matches('/'));
    let mut res = agent()
        .get(url)
        .header(header::AUTHORIZATION, format!("{BEARER}{token}"))
        .call()
        .map_err(bare)?;

    match res.status() {
        StatusCode::OK => read_docs(&mut res),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(Error::Key),
        status => Err(Error::Status(status)),
    }
}

/// Posts the state to the webhook of Andon's Hansei connection. The address carries its
/// own signature: it is a secret and stands in no error.
pub fn send(hook: &str, state: &State) -> Result<(), Error> {
    let raw = serde_json::to_vec(&HookBody { state }).map_err(|e| Error::Request(e.to_string()))?;
    let res = agent()
        .post(hook)
        .header(header::CONTENT_TYPE, JSON_TYPE)
        .send(&raw[..])
        .map_err(bare)?;

    match res.status() {
        StatusCode::NOT_FOUND => Err(Error::Hook),
        status if status >= StatusCode::MULTIPLE_CHOICES => Err(Error::Status(status)),
        _ => Ok(()),
    }
}

// Follows no redirect: it would carry the token to another port, a POST would become a GET,
// and a login page would count as success. Andon's certificate comes from a home CA, which
// only the system's store knows. Uses no proxy: Andon is in the home network, and ureq would
// send the token of a plain http address through one.
fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();

    Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .max_redirects(0)
        .proxy(None)
        .http_status_as_error(false)
        .tls_config(tls)
        .build()
        .new_agent()
}

// Reads the first JSON value; only the position of a fault is reported, as the parser's
// message may quote what the server sent.
fn read_docs(res: &mut Response<Body>) -> Result<Docs, Error> {
    let reader = res.body_mut().as_reader().take(MAX_ANSWER);
    let mut json = serde_json::Deserializer::from_reader(reader);

    let docs = Option::<Docs>::deserialize(&mut json)
        .map_err(|e| Error::Unreadable(format!("line {} column {}", e.line(), e.column())))?;
    Ok(docs.unwrap_or_default())
}

// Drops the address from a network error, the caller knows it. Only kinds whose text
// cannot hold the address or a header are passed on.
fn bare(err: ureq::Error) -> Error {
    use ureq::Error as E;

    let text = match err {
        E::Io(e) => e.to_string(),
        e @ (E::Timeout(_) | E::HostNotFound | E::ConnectionFailed | E::Tls(_) | E::Rustls(_)) => {
            e.to_string()
        }
        _ => "request failed".to_owned(),
    };
    Error::Request(text)
}

// Go reads null as the empty value, so does this.
fn null_default<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(de)?.unwrap_or_default())
}
