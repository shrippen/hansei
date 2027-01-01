//! The batches on disk, one YAML file each.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::{fs, io};

use jiff::Timestamp;

use crate::{Batch, Status};

const BATCH_DIR: &str = "batches";
const EXT: &str = "yaml";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("batch: not found")]
    NotFound,
    #[error("batch {name}: {source}")]
    Format {
        name: String,
        source: serde_norway::Error,
    },
    #[error("batch: {0}")]
    Io(#[from] io::Error),
}

/// The outside findings batches work on.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Claims {
    /// Those of open batches, sorted.
    pub open: Vec<String>,
    /// Those of finished, failed and discarded batches: when the last such batch was made.
    pub past: BTreeMap<String, Timestamp>,
}

/// All batches. Whoever changes one saves it here.
pub struct Store {
    dir: PathBuf,
    batches: BTreeMap<String, Batch>,
}

impl Store {
    /// Loads all batches of the data folder. One that cannot be read is an error: it would
    /// otherwise vanish without a word.
    pub fn open(data_dir: &Path) -> Result<Self, Error> {
        let dir = data_dir.join(BATCH_DIR);
        hansei_files::create_dir(&dir, hansei_files::PRIVATE_DIR)?;
        let mut batches = BTreeMap::new();
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != EXT) || !path.is_file() {
                continue;
            }
            let batch: Batch =
                serde_norway::from_str(&fs::read_to_string(&path)?).map_err(|source| {
                    Error::Format {
                        name: path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        source,
                    }
                })?;
            batches.insert(batch.id.clone(), batch);
        }
        Ok(Self { dir, batches })
    }

    pub fn get(&self, id: &str) -> Result<&Batch, Error> {
        self.batches.get(id).ok_or(Error::NotFound)
    }

    /// To change a batch; save it afterwards.
    pub fn get_mut(&mut self, id: &str) -> Result<&mut Batch, Error> {
        self.batches.get_mut(id).ok_or(Error::NotFound)
    }

    /// The batches without discarded ones, newest change first.
    pub fn all(&self) -> Vec<&Batch> {
        let mut out: Vec<_> = self
            .batches
            .values()
            .filter(|batch| batch.status != Status::Discarded)
            .collect();
        out.sort_by_key(|batch| std::cmp::Reverse(batch.updated));
        out
    }

    pub fn claims(&self) -> Claims {
        let mut claims = Claims::default();
        for batch in self.batches.values() {
            if !matches!(
                batch.status,
                Status::Done | Status::Failed | Status::Discarded
            ) {
                claims.open.extend(batch.claims.iter().cloned());
                continue;
            }
            for id in &batch.claims {
                let last = claims.past.entry(id.clone()).or_insert(batch.created);
                *last = batch.created.max(*last);
            }
        }
        claims.open.sort();
        claims
    }

    /// Saves a new batch and adds it; one that cannot be saved is not added.
    pub fn put(&mut self, batch: Batch) -> Result<(), Error> {
        self.write(&batch)?;
        self.batches.insert(batch.id.clone(), batch);
        Ok(())
    }

    /// Saves a batch that was changed. The batch remembers whether that worked, so every view
    /// of it can say so.
    pub fn save(&mut self, id: &str) -> Result<(), Error> {
        let written = self.write(self.get(id)?);
        self.get_mut(id)?.save_error = written.as_ref().err().map(ToString::to_string);
        written
    }

    fn write(&self, batch: &Batch) -> Result<(), Error> {
        let raw = serde_norway::to_string(batch).map_err(|source| Error::Format {
            name: batch.id.clone(),
            source,
        })?;
        let path = self.dir.join(format!("{}.{EXT}", safe_name(&batch.id)));
        Ok(hansei_files::write(
            &path,
            raw.as_bytes(),
            hansei_files::PRIVATE_FILE,
        )?)
    }
}

fn safe_name(id: &str) -> String {
    id.replace(['/', '\\', '.'], "_")
}
