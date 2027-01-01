use std::collections::HashMap;
use std::fmt::Display;
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use hansei_batch::{Status, Store};
use hansei_config::Config;
use hansei_i18n as i18n;
use hansei_journal::Journal;
use hansei_llm::Provider;
use hansei_rules::Report;
use hansei_secrets::{Keys, System};
use hansei_stats::Stats;
use hansei_vault::Vault;
use jiff::{Timestamp, Zoned};

use crate::andon::Docs;
use crate::andon_state::Sender;
use crate::events::Hub;
use crate::runs::Runs;
use crate::{Error, Factory, Result, default_provider};

const LOCK_NAME: &str = "hansei.lock";
/// Gathers changes that come together, e.g. a file accepted change by change; Andon takes at
/// most 60 states a minute.
const SEND_DELAY: Duration = Duration::from_secs(2);

/// Tells the time; tests replace it.
pub type Clock = Box<dyn Fn() -> Zoned + Send + Sync>;

/// How a service runs.
pub struct Options {
    pub data_dir: PathBuf,
    /// Empty: from the settings or the system.
    pub lang: String,
    pub version: String,
    pub demo: bool,
    /// List of releases; empty: never ask (tests, demo).
    pub update_url: String,
    pub now: Clock,
    pub providers: Factory,
    pub keys: Box<dyn Keys>,
    pub send_delay: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            data_dir: hansei_config::data_dir(),
            lang: String::new(),
            version: String::new(),
            demo: false,
            update_url: String::new(),
            now: Box::new(Zoned::now),
            providers: Box::new(default_provider),
            keys: Box::new(System),
            send_delay: SEND_DELAY,
        }
    }
}

/// Owns the vault, the batches and the AI runs. A clone is another handle on the same one.
#[derive(Clone)]
pub struct Service(pub(crate) Arc<Core>);

/// Locks are taken in this order: `report` or `providers`, then `store`, then `runs`, then the
/// others. Who holds one never takes one before it.
pub(crate) struct Core {
    /// Swapped as a whole when the settings change; a run keeps the one it began with.
    config: RwLock<Arc<Config>>,
    pub options: Options,
    pub lang: &'static str,
    pub vault: Vault,
    store: Mutex<Store>,
    pub journal: Journal,
    pub stats: Stats,
    /// Held while this process owns the data folder.
    lock: Mutex<Option<File>>,

    pub providers: Mutex<HashMap<String, Arc<dyn Provider>>>,
    pub hub: Mutex<Hub>,
    pub runs: Mutex<Runs>,
    threads: Mutex<Vec<JoinHandle<()>>>,
    pub report: Mutex<Option<Arc<Report>>>,
    pub docs: Mutex<Docs>,
    pub sender: Sender,
    /// Whether a request for the latest release is on its way.
    pub is_asking: Mutex<bool>,
    is_closed: AtomicBool,
}

/// A lock whose holder panicked still guards usable data here: each change is one step.
pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// Starts the service with an exclusive lock on the data folder.
    pub fn open(config: Config, options: Options) -> Result<Self> {
        let dir = options.data_dir.clone();
        hansei_files::create_dir(&dir, hansei_files::PRIVATE_DIR)?;
        let lock = take_lock(&dir)?;
        let vault = Vault::open(&config)?;
        vault.scan();

        let wanted = match options.lang.as_str() {
            "" => &config.language,
            lang => lang,
        };
        let service = Self(Arc::new(Core {
            lang: i18n::lang(wanted),
            vault,
            store: Mutex::new(Store::open(&dir)?),
            journal: Journal::open(&dir)?,
            stats: Stats::open(&dir)?,
            lock: Mutex::new(Some(lock)),
            config: RwLock::new(Arc::new(config)),
            options,
            providers: Mutex::default(),
            hub: Mutex::default(),
            runs: Mutex::default(),
            threads: Mutex::default(),
            report: Mutex::default(),
            docs: Mutex::default(),
            sender: Sender::default(),
            is_asking: Mutex::default(),
            is_closed: AtomicBool::new(false),
        }));
        service.recover_runs();
        if !service.config().import_queue.is_empty() {
            service.raise(service.import_queue().map(drop));
        }
        service.spawn_sender();
        service.wake_andon();
        Ok(service)
    }

    /// Stops running AI tasks, waits for them and releases the data folder. What still waits
    /// for the network ends on its own and changes nothing any more.
    pub fn close(&self) {
        if self.0.is_closed.swap(true, Ordering::SeqCst) {
            return;
        }
        locked(&self.0.runs).cancel_all();
        let threads = std::mem::take(&mut *locked(&self.0.threads));
        for thread in threads {
            let _ = thread.join();
        }
        self.0.sender.finish();
        locked(&self.0.hub).close();
        locked(&self.0.lock).take();
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.0.is_closed.load(Ordering::SeqCst)
    }

    /// Runs `work` in the background; closing waits for it.
    pub(crate) fn spawn(&self, work: impl FnOnce() + Send + 'static) {
        let mut threads = locked(&self.0.threads);
        threads.retain(|thread| !thread.is_finished());
        threads.push(thread::spawn(work));
    }

    /// The language of texts the core produces.
    #[must_use]
    pub fn lang(&self) -> &'static str {
        self.0.lang
    }

    pub(crate) fn text(&self, key: &str, args: &[&dyn Display]) -> String {
        i18n::t(self.0.lang, key, args)
    }

    /// An error in the user's language.
    pub(crate) fn error(&self, key: &str, args: &[&dyn Display]) -> Error {
        Error::Text(self.text(key, args))
    }

    pub(crate) fn config(&self) -> Arc<Config> {
        let config = self.0.config.read();
        Arc::clone(&config.unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn replace_config(&self, config: Config) {
        let mut current = self
            .0
            .config
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        *current = Arc::new(config);
    }

    pub(crate) fn store(&self) -> MutexGuard<'_, Store> {
        locked(&self.0.store)
    }

    pub(crate) fn now(&self) -> Zoned {
        (self.0.options.now)()
    }

    pub(crate) fn timestamp(&self) -> Timestamp {
        self.now().timestamp()
    }

    /// Marks runs that were cut off by a restart.
    fn recover_runs(&self) {
        let mut store = self.store();
        let cut: Vec<String> = store
            .all()
            .into_iter()
            .filter(|batch| batch.status == Status::Working || batch.revising)
            .map(|batch| batch.id.clone())
            .collect();
        for id in cut {
            let Ok(batch) = store.get_mut(&id) else {
                continue;
            };
            if batch.status == Status::Working {
                batch.status = Status::Failed;
                batch.error = self.text("interrupted", &[]);
            }
            batch.revising = false;
            batch.progress.clear();
            self.raise(self.save(&mut store, &id));
        }
    }
}

/// Makes sure only one process writes the data folder.
fn take_lock(dir: &Path) -> Result<File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_NAME))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}
