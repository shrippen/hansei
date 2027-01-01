//! Loads and saves Hansei's settings (`config.yaml`).

mod folders;
mod model;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::{env, fs, io};

pub use folders::{clean_folder, within};
use folders::{clean_folders, expand_home};
pub use model::{Andon, Checks, Config, Provider, ProviderKind, Rulebook, Style};

const DEFAULT_BATCH_FILES: usize = 15;
const DEFAULT_REVIEW_DAYS: i64 = 180;
const DEFAULT_TURNS: usize = 40;
const CONFIG_ENV: &str = "HANSEI_CONFIG";
const DATA_ENV: &str = "HANSEI_DATA";
/// $ per million tokens of the default model.
const DEFAULT_PRICE_IN: f64 = 5.0;
const DEFAULT_PRICE_OUT: f64 = 25.0;

/// Name of Andon's read token in the keyring; no AI provider may have it.
pub const ANDON_KEY: &str = "andon";
/// Name of the address that takes Hansei's state; no AI provider may have it.
pub const ANDON_HOOK_KEY: &str = "andon-webhook";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("config: not found: {0}")]
    NotFound(PathBuf),
    #[error("config {path}: {source}")]
    Syntax {
        path: PathBuf,
        source: serde_norway::Error,
    },
    #[error("config: {0}")]
    Invalid(String),
    #[error("config: {0}")]
    Io(#[from] io::Error),
}

/// Whether a keyring name belongs to Andon.
pub fn is_andon_name(name: &str) -> bool {
    name == ANDON_KEY || name == ANDON_HOOK_KEY
}

/// Whether this is an http or https address.
pub fn is_web_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// Whether an optional check is enabled (default on).
pub fn check_on(flag: Option<bool>) -> bool {
    flag.unwrap_or(true)
}

/// `$HANSEI_CONFIG` or `$XDG_CONFIG_HOME/hansei/config.yaml`.
pub fn default_path() -> PathBuf {
    if let Some(path) = set_var(CONFIG_ENV) {
        return path;
    }
    let dir = set_var("XDG_CONFIG_HOME").filter(|dir| dir.is_absolute());
    dir.unwrap_or_else(|| home().join(".config"))
        .join("hansei")
        .join("config.yaml")
}

/// `$HANSEI_DATA` or `$XDG_DATA_HOME/hansei`; batches, journal and stats live there.
pub fn data_dir() -> PathBuf {
    if let Some(path) = set_var(DATA_ENV) {
        return path;
    }
    let dir = set_var("XDG_DATA_HOME");
    dir.unwrap_or_else(|| home().join(".local").join("share"))
        .join("hansei")
}

fn set_var(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home() -> PathBuf {
    set_var("HOME").unwrap_or_default()
}

impl Config {
    /// Reads the settings and fills defaults.
    pub fn load(path: &Path) -> Result<Self, Error> {
        let config = Self::read(path)?;
        config.validate()?;
        Ok(config)
    }

    /// Like [`Config::load`], but the values may be invalid, e.g. to repair them.
    pub fn read(path: &Path) -> Result<Self, Error> {
        let raw = fs::read_to_string(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => Error::NotFound(path.to_owned()),
            _ => Error::Io(error),
        })?;
        // An empty file is YAML's null.
        let parsed: Option<Self> =
            serde_norway::from_str(&raw).map_err(|source| Error::Syntax {
                path: path.to_owned(),
                source,
            })?;

        let mut config = parsed.unwrap_or_default();
        config.path = path.to_owned();
        config.fill();
        Ok(config)
    }

    /// Settings with defaults for a vault, not yet saved.
    pub fn new(path: &Path, vault: &str) -> Self {
        let mut config = Self {
            vault: vault.to_owned(),
            path: path.to_owned(),
            ..Self::default()
        };
        config.fill();
        config
    }

    /// The file the settings were loaded from.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the settings; only you may read them, they name your private folders.
    pub fn save(&self) -> Result<(), Error> {
        if let Some(dir) = self.path.parent() {
            hansei_files::create_dir(dir, hansei_files::PRIVATE_DIR)?;
        }
        let raw = serde_norway::to_string(self).map_err(|source| Error::Syntax {
            path: self.path.clone(),
            source,
        })?;
        Ok(hansei_files::write(
            &self.path,
            raw.as_bytes(),
            hansei_files::PRIVATE_FILE,
        )?)
    }

    /// Sets defaults for missing values and normalises folder lists.
    fn fill(&mut self) {
        if self.max_batch_files == 0 {
            self.max_batch_files = DEFAULT_BATCH_FILES;
        }
        if self.max_turns == 0 {
            self.max_turns = DEFAULT_TURNS;
        }
        if self.checks.review_days <= 0 {
            self.checks.review_days = DEFAULT_REVIEW_DAYS;
        }
        if self.providers.is_empty() {
            self.providers = vec![default_provider()];
        }
        if self.provider.is_empty() {
            self.provider.clone_from(&self.providers[0].name);
        }

        self.vault = expand_home(&self.vault);
        self.import_queue = expand_home(&self.import_queue);
        for folders in [&mut self.allow, &mut self.block, &mut self.local_only] {
            *folders = clean_folders(folders);
        }
    }

    /// Reports settings that make the vault unusable.
    pub fn validate(&self) -> Result<(), Error> {
        let invalid = |text: String| Err(Error::Invalid(text));
        if self.vault.is_empty() {
            return invalid("vault is not set".into());
        }
        if !Path::new(&self.vault).is_absolute() {
            return invalid(format!("vault must be an absolute path: {}", self.vault));
        }
        if self.provider_by_name(&self.provider).is_none() {
            return invalid(format!("provider {:?} is not configured", self.provider));
        }
        if let Some(taken) = self.providers.iter().find(|p| is_andon_name(&p.name)) {
            return invalid(format!("provider name {:?} is reserved", taken.name));
        }
        if !self.andon.url.is_empty() && !is_web_url(&self.andon.url) {
            return invalid(format!(
                "andon.url needs http:// or https://: {}",
                self.andon.url
            ));
        }
        if !self.month_limit.is_finite() || self.month_limit < 0.0 {
            return invalid(format!("month_limit is no amount: {}", self.month_limit));
        }
        Ok(())
    }

    /// Finds a configured provider.
    pub fn provider_by_name(&self, name: &str) -> Option<&Provider> {
        self.providers.iter().find(|p| p.name == name)
    }

    /// The rule notes of a folder: the longest matching rulebook, else the defaults.
    pub fn rulebook_files(&self, folder: &str) -> &[String] {
        let books = self
            .rulebooks
            .iter()
            .map(|book| (book.folder.as_str(), book.files.as_ref()));
        nearest(folder, books)
            .flatten()
            .unwrap_or(&self.default_rules)
    }

    /// Every rulebook note: default rules and all rulebooks, each once.
    pub fn rule_files(&self) -> Vec<&str> {
        let mut seen = HashSet::new();
        let books = self
            .rulebooks
            .iter()
            .flat_map(|book| book.files.iter().flatten());
        self.default_rules
            .iter()
            .chain(books)
            .map(String::as_str)
            .filter(|file| seen.insert(*file))
            .collect()
    }

    /// The frontmatter keys a note needs (longest folder match).
    pub fn required_keys(&self, note: &str) -> &[String] {
        let required = self
            .checks
            .required
            .iter()
            .map(|(folder, keys)| (folder.as_str(), keys));
        nearest(note, required).map_or(&[], Vec::as_slice)
    }
}

/// What belongs to the innermost folder around a path; the first one wins a tie.
fn nearest<'a, T>(rel: &str, folders: impl Iterator<Item = (&'a str, T)>) -> Option<T> {
    let mut best: Option<(usize, T)> = None;
    for (folder, value) in folders {
        let folder = clean_folder(folder);
        if within(rel, &folder) && best.as_ref().is_none_or(|(len, _)| folder.len() > *len) {
            best = Some((folder.len(), value));
        }
    }
    best.map(|(_, value)| value)
}

fn default_provider() -> Provider {
    Provider {
        name: "claude".into(),
        kind: ProviderKind::Anthropic,
        model: "claude-opus-5".into(),
        fallback: "default".into(),
        price_in: DEFAULT_PRICE_IN,
        price_out: DEFAULT_PRICE_OUT,
        currency: "$".into(),
        ..Provider::default()
    }
}
