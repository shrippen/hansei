//! Whether a newer release exists, asked at most once a day.

use std::fs;
use std::path::PathBuf;
use std::thread;

use hansei_files::PRIVATE_FILE;
use hansei_update::{Release, latest, newer, numbered};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::service::locked;
use crate::{Error, Event, EventKind, Result, Service};

const FILE_NAME: &str = "update.yaml";
const EVERY: SignedDuration = SignedDuration::from_hours(24);

/// What `update.yaml` keeps, so a restart does not ask again.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Memory {
    /// Also when nothing came back: at most one request a day.
    asked: Timestamp,
    latest: Release,
    /// The version whose hint you closed.
    #[serde(skip_serializing_if = "String::is_empty")]
    dismissed: String,
}

/// `is_asking` in [`crate::service::Core`] guards the memory; reads and writes go through
/// the file.
impl Service {
    /// The release to point at, None if there is none or the check is off. An old answer is
    /// renewed in the background; failures stay silent.
    pub(crate) fn new_release(&self) -> Option<Release> {
        if self.config().no_update_check || !self.is_update_offered() {
            return None;
        }

        let mut is_asking = locked(&self.0.is_asking);
        let mut memory = self.read_memory();
        let age = self.timestamp().duration_since(memory.asked);
        let is_old = age >= EVERY || age.is_negative();
        if is_old && !*is_asking && !self.is_closed() {
            memory.asked = self.timestamp();
            // The time is saved first: if that fails, nobody asks, or every start would.
            if self.write_memory(&memory).is_ok() {
                *is_asking = true;
                let service = self.clone();
                thread::spawn(move || service.ask_latest());
            }
        }
        let Memory {
            latest, dismissed, ..
        } = memory;
        let is_new = newer(&latest.version, &self.0.options.version);
        (is_new && latest.version != dismissed).then_some(latest)
    }

    /// False in the demo, in a store build, with `HANSEI_UPDATE_CHECK=0` and in a build
    /// without a version: "dev" has no newer one.
    pub(crate) fn is_update_offered(&self) -> bool {
        let options = &self.0.options;
        !options.update_url.is_empty() && !options.demo && numbered(&options.version)
    }

    /// Asks once. Closing does not wait for it; what comes later is dropped.
    fn ask_latest(&self) {
        let answer = latest(&self.0.options.update_url);
        let mut is_asking = locked(&self.0.is_asking);
        *is_asking = false;
        let Ok(latest) = answer else {
            return;
        };
        if self.is_closed() {
            return;
        }
        let is_new = newer(&latest.version, &self.0.options.version);
        let mut memory = self.read_memory(); // the hint may have been closed meanwhile
        memory.latest = latest;
        let is_saved = self.write_memory(&memory).is_ok();
        drop(is_asking);
        if is_saved && is_new {
            self.publish(&Event::new(EventKind::Vault)); // the start page loads again
        }
    }

    /// Hides the hint for the version it showed; the next release shows again.
    pub(crate) fn hide_update(&self, version: &str) -> Result<()> {
        let _guard = locked(&self.0.is_asking);
        let mut memory = self.read_memory();
        version.clone_into(&mut memory.dismissed);
        self.write_memory(&memory)
    }

    fn memory_path(&self) -> PathBuf {
        self.0.options.data_dir.join(FILE_NAME)
    }

    /// An empty memory if the file is missing or broken.
    fn read_memory(&self) -> Memory {
        fs::read_to_string(self.memory_path())
            .ok()
            .and_then(|raw| serde_norway::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn write_memory(&self, memory: &Memory) -> Result<()> {
        let raw = serde_norway::to_string(memory).map_err(|e| Error::Text(e.to_string()))?;
        Ok(hansei_files::write(
            &self.memory_path(),
            raw.as_bytes(),
            PRIVATE_FILE,
        )?)
    }
}
