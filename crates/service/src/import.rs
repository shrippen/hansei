use std::collections::HashSet;
use std::path::Path;

use hansei_batch::legacy_batches;

use crate::{Event, Result, Service};

impl Service {
    /// Reads new folders from the old review-queue/.
    pub(crate) fn import_queue(&self) -> Result<usize> {
        let config = self.config();
        if config.import_queue.is_empty() {
            return Ok(0);
        }
        let mut store = self.store();
        let known: HashSet<String> = store
            .all()
            .into_iter()
            .filter(|batch| !batch.import_dir.is_empty())
            .map(|batch| batch.import_dir.clone())
            .collect();
        let read = |path: &str| self.0.vault.read(path);
        let found = legacy_batches(Path::new(&config.import_queue), read, &known)?;
        let count = found.len();
        for mut batch in found {
            batch.summary = self.text("importSummary", &[]);
            let id = batch.id.clone();
            store.put(batch)?;
            self.publish(&Event::batch(&id));
        }
        Ok(count)
    }
}
