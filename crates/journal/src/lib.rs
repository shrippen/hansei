//! Records every write to the vault with the text before and after, so a file or a whole
//! batch can be undone. The log only grows: one YAML document per write, in `journal.yaml`.

#[cfg(test)]
mod tests;

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

const LOG_NAME: &str = "journal.yaml";
const ID_BYTES: usize = 6;
/// Starts each record. Lines of a note cannot be mistaken for it: YAML indents them.
const RECORD_START: &str = "---\n";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("journal: unknown entry")]
    Unknown,
    #[error("journal: {0}")]
    Io(#[from] io::Error),
    #[error("journal: {0}")]
    Format(#[from] serde_norway::Error),
}

/// One write.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub batch: String,
    pub title: String,
    pub path: String,
    pub existed: bool,
    pub before: String,
    pub after: String,
    pub after_hash: String,
    pub time: Timestamp,
    /// Known from a later record, see `undo_of`.
    #[serde(skip)]
    pub undone: bool,
    /// Earlier write of the same batch to this note, still in place.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub follows: String,
}

/// What the log holds: a write, or that one was undone.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Record {
    Undo {
        #[serde(rename = "undoOf")]
        undo_of: String,
        time: Timestamp,
    },
    Write(Entry),
}

/// The log of writes.
pub struct Journal {
    path: PathBuf,
    entries: Mutex<Vec<Entry>>,
}

impl Journal {
    /// Loads the log from the data folder; a record that cannot be read is left out.
    pub fn open(data_dir: &Path) -> Result<Self, Error> {
        let path = data_dir.join(LOG_NAME);
        let raw = match fs::read(&path) {
            Ok(raw) => String::from_utf8_lossy(&raw).into_owned(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            path,
            entries: Mutex::new(parse(&raw)),
        })
    }

    /// Records a write and returns the ID of its entry. Without a time it gets the present one.
    pub fn add(&self, mut entry: Entry) -> Result<String, Error> {
        let mut entries = self.entries();
        entry.id = new_id();
        if entry.time == Timestamp::default() {
            entry.time = Timestamp::now();
        }
        let id = entry.id.clone();
        self.append(&Record::Write(entry.clone()))?;
        entries.push(entry);
        Ok(id)
    }

    /// Records that a write was taken back.
    pub fn mark_undone(&self, id: &str, now: Timestamp) -> Result<(), Error> {
        let mut entries = self.entries();
        let entry = entries
            .iter_mut()
            .find(|entry| entry.id == id)
            .ok_or(Error::Unknown)?;
        self.append(&Record::Undo {
            undo_of: id.to_owned(),
            time: now,
        })?;
        entry.undone = true;
        Ok(())
    }

    pub fn get(&self, id: &str) -> Result<Entry, Error> {
        self.entries()
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
            .ok_or(Error::Unknown)
    }

    /// The entries, newest first; limit 0 means all.
    pub fn list(&self, limit: usize) -> Vec<Entry> {
        let mut out = self.entries().clone();
        out.sort_by_key(|entry| std::cmp::Reverse(entry.time));
        if limit > 0 {
            out.truncate(limit);
        }
        out
    }

    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn append(&self, record: &Record) -> Result<(), Error> {
        if let Some(dir) = self.path.parent() {
            hansei_files::create_dir(dir, hansei_files::PRIVATE_DIR)?;
        }
        let text = format!("{RECORD_START}{}", serde_norway::to_string(record)?);
        let mut log = OpenOptions::new()
            .create(true)
            .read(true)
            .append(true)
            .mode(hansei_files::PRIVATE_FILE)
            .open(&self.path)?;
        // Not behind half a line that a crash left.
        let text = if is_cut(&mut log)? {
            format!("\n{text}")
        } else {
            text
        };
        log.write_all(text.as_bytes())?;
        // On the disk before the note changes, also if the power fails.
        Ok(log.sync_data()?)
    }
}

/// Whether the log ends in the middle of a line.
fn is_cut(log: &mut fs::File) -> io::Result<bool> {
    if log.metadata()?.len() == 0 {
        return Ok(false);
    }
    let mut last = [0];
    log.seek(SeekFrom::End(-1))?;
    log.read_exact(&mut last)?;
    Ok(last != *b"\n")
}

/// Whether a record was written to its end: the time comes after all texts.
fn is_whole(entry: &Entry) -> bool {
    !entry.id.is_empty() && entry.time != Timestamp::default()
}

fn parse(raw: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for text in format!("\n{raw}").split(&format!("\n{RECORD_START}")) {
        match serde_norway::from_str(text) {
            Ok(Record::Write(entry)) if is_whole(&entry) => entries.push(entry),
            Ok(Record::Undo { undo_of, .. }) => {
                entries
                    .iter_mut()
                    .filter(|entry| entry.id == undo_of)
                    .for_each(|entry| entry.undone = true);
            }
            _ => {}
        }
    }
    entries
}

fn new_id() -> String {
    let mut bytes = [0; ID_BYTES];
    // Without random numbers the system cannot run Hansei's network code either.
    getrandom::fill(&mut bytes).expect("the system's random numbers");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
