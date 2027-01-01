//! Keeps API keys outside the settings file: in the desktop keyring (Secret Service, which is
//! KWallet on Plasma) or, on servers, in environment variables.

use std::collections::HashMap;
use std::env;
use std::sync::{Mutex, PoisonError};

use keyring::Entry;
use keyring::secret_service::{SsCredential, get_collection};
use secret_service::EncryptionType;
use secret_service::blocking::SecretService;

const SERVICE: &str = "hansei";
const ENV_PREFIX: &str = "HANSEI_KEY_";
/// Where Hansei keeps its keys.
const COLLECTION: &str = "default";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("secrets: no key stored")]
    Missing,
    #[error("secrets: {0}")]
    Keyring(keyring::Error),
}

impl From<keyring::Error> for Error {
    fn from(error: keyring::Error) -> Self {
        match error {
            keyring::Error::NoEntry => Self::Missing,
            other => Self::Keyring(other),
        }
    }
}

/// Where the service finds its keys; the demo and tests use [`Memory`].
pub trait Keys: Send + Sync {
    fn get(&self, provider: &str) -> Result<String, Error>;
    /// An empty key deletes the stored one.
    fn set(&self, provider: &str, key: &str) -> Result<(), Error>;

    fn has(&self, provider: &str) -> bool {
        self.get(provider).is_ok()
    }
}

/// The keyring of the desktop and the environment.
pub struct System;

impl Keys for System {
    fn get(&self, provider: &str) -> Result<String, Error> {
        get(provider)
    }

    fn set(&self, provider: &str, key: &str) -> Result<(), Error> {
        set(provider, key)
    }
}

/// Keys that end with the program.
#[derive(Default)]
pub struct Memory(Mutex<HashMap<String, String>>);

impl Keys for Memory {
    fn get(&self, provider: &str) -> Result<String, Error> {
        let keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        keys.get(provider).cloned().ok_or(Error::Missing)
    }

    fn set(&self, provider: &str, key: &str) -> Result<(), Error> {
        let mut keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if key.is_empty() {
            keys.remove(provider);
        } else {
            keys.insert(provider.to_owned(), key.to_owned());
        }
        Ok(())
    }
}

/// The key of a provider: environment first, then the keyring.
pub fn get(provider: &str) -> Result<String, Error> {
    if let Some(key) = env::var(env_name(provider))
        .ok()
        .filter(|key| !key.is_empty())
    {
        return Ok(key);
    }
    Ok(entry(provider)?.get_password()?)
}

/// Stores a key in the keyring; an empty key deletes it.
pub fn set(provider: &str, key: &str) -> Result<(), Error> {
    let entry = entry(provider)?;
    if !key.is_empty() {
        return Ok(entry.set_password(key)?);
    }
    match entry.delete_credential() {
        Err(keyring::Error::NoEntry) => Ok(()),
        result => Ok(result?),
    }
}

/// Whether a key is available, without returning it.
pub fn has(provider: &str) -> bool {
    get(provider).is_ok()
}

/// The entry of a provider. The keyring crate unlocks only what it stored itself, so a key of
/// Hansei before the Rust port could not be read from a locked keyring.
fn entry(provider: &str) -> Result<Entry, Error> {
    let entry = Entry::new(SERVICE, provider)?;
    if entry.get_credential().is::<SsCredential>() {
        unlock()?; // dismissed: do not ask a second time
    }
    Ok(entry)
}

fn unlock() -> Result<(), Error> {
    let service = SecretService::connect(EncryptionType::Dh)
        .map_err(|error| keyring::Error::PlatformFailure(Box::new(error)))?;
    get_collection(&service, COLLECTION)?;
    Ok(())
}

/// The variable of a provider, e.g. "my-claude" → `HANSEI_KEY_MY_CLAUDE`.
fn env_name(provider: &str) -> String {
    let plain = |c: char| {
        if c.is_ascii_alphanumeric() {
            c.to_ascii_uppercase()
        } else {
            '_'
        }
    };
    ENV_PREFIX
        .chars()
        .chain(provider.chars().map(plain))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_variable() {
        assert_eq!(env_name("claude"), "HANSEI_KEY_CLAUDE");
        assert_eq!(env_name("andon-webhook"), "HANSEI_KEY_ANDON_WEBHOOK");
        assert_eq!(env_name("büro 2"), "HANSEI_KEY_B_RO_2");
        assert_eq!(env_name("groß"), "HANSEI_KEY_GRO_");
    }

    /// Uses the keyring crate's store in memory, never the real one.
    #[test]
    fn a_missing_key_is_its_own_error() {
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
        assert!(matches!(get("hansei-test-none"), Err(Error::Missing)));
        assert!(!has("hansei-test-none"));
        set("hansei-test-none", "").unwrap();
        set("hansei-test-none", "key").unwrap();
    }
}
