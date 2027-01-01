//! Asks whether a newer release exists. It never downloads or installs one.
//!
//! ```text
//! GET versions.json   no parameters, no cookies: nothing tells who asks
//! ```
//!
//! Format and rules: shrippen.github.io, overview/VERSIONS.md.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize};
use ureq::Agent;
use ureq::http::StatusCode;
use ureq::tls::{RootCerts, TlsConfig};

#[cfg(test)]
mod tests;

/// The list of releases.
#[cfg(not(feature = "noupdate"))]
pub const URL: &str = "https://shrippen.github.io/versions.json";
/// Empty: this build never asks, the store reports updates.
#[cfg(feature = "noupdate")]
pub const URL: &str = "";

const PROJECT: &str = "hansei";
const FORMAT: u32 = 1;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_BYTES: u64 = 1 << 20;
const HTTPS: &str = "https://";

/// Why the list could not be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("update: {0}")]
    Request(#[from] ureq::Error),
    #[error("update: {0}")]
    Status(StatusCode),
    #[error("update: {0}")]
    Unreadable(#[from] serde_json::Error),
}

/// The latest release and its page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    #[serde(deserialize_with = "null_default")]
    pub version: String,
    #[serde(deserialize_with = "null_default")]
    pub url: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct List {
    #[serde(deserialize_with = "null_default")]
    format: u32,
    #[serde(deserialize_with = "null_default")]
    projects: HashMap<String, Option<Release>>,
}

/// Reads the latest release; the empty `Release` if the list has none for Hansei.
pub fn latest(url: &str) -> Result<Release, Error> {
    let mut res = agent().get(url).call()?;
    if res.status() != StatusCode::OK {
        return Err(Error::Status(res.status()));
    }

    let reader = res.body_mut().as_reader().take(MAX_BYTES);
    let mut json = serde_json::Deserializer::from_reader(reader);
    let mut list = Option::<List>::deserialize(&mut json)?.unwrap_or_default();

    let release = list.projects.remove(PROJECT).flatten().unwrap_or_default();
    if list.format != FORMAT || !usable(&release) {
        return Ok(Release::default());
    }
    Ok(release)
}

// Only a numbered release with a web page, safe to show, is passed on.
fn usable(release: &Release) -> bool {
    numbered(&release.version)
        && release.url.starts_with(HTTPS)
        && printable(&release.version)
        && printable(&release.url)
}

// The system's certificate store, as Go uses it, e.g. behind a proxy with its own CA.
fn agent() -> Agent {
    let tls = TlsConfig::builder()
        .root_certs(RootCerts::PlatformVerifier)
        .build();

    Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .tls_config(tls)
        .build()
        .new_agent()
}

// Keeps control and other invisible characters away from the terminal. Std knows which
// those are only through `escape_debug`, which also escapes quotes and the backslash, and
// combining marks: those are refused too, a release has none.
fn printable(s: &str) -> bool {
    s.chars()
        .all(|c| matches!(c, '\'' | '"' | '\\') || c.escape_debug().count() == 1)
}

/// Whether version `a` is newer than `b`: parts compare as numbers, missing ones count 0,
/// what follows "-" or "+" is ignored. A build without a number, e.g. "dev", has no newer.
pub fn newer(a: &str, b: &str) -> bool {
    let (Some(x), Some(y)) = (parts(a), parts(b)) else {
        return false;
    };
    let at = |list: &[i64], i: usize| list.get(i).copied().unwrap_or(0);

    (0..x.len().max(y.len()))
        .map(|i| at(&x, i).cmp(&at(&y, i)))
        .find(|order| order.is_ne())
        == Some(Ordering::Greater)
}

/// Whether `v` is a version; "dev" is none.
pub fn numbered(v: &str) -> bool {
    parts(v).is_some()
}

// Splits "v0.10.0-rc1" into 0, 10, 0; None if it is no version.
fn parts(v: &str) -> Option<Vec<i64>> {
    let v = v.strip_prefix('v').unwrap_or(v);
    let v = v.find(['-', '+']).map_or(v, |end| &v[..end]);
    v.split('.').map(|part| part.parse().ok()).collect()
}

// Go reads null as the empty value, so does this.
fn null_default<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(de)?.unwrap_or_default())
}
