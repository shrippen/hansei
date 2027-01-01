//! Keeps API keys outside the settings file: in the desktop keyring (Secret Service, which is
//! KWallet on Plasma) or, on servers, in environment variables.

use std::env;

use keyring::Entry;

const SERVICE: &str = "hansei";
const ENV_PREFIX: &str = "HANSEI_KEY_";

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

/// The key of a provider: environment first, then the keyring.
pub fn get(provider: &str) -> Result<String, Error> {
    if let Some(key) = env::var(env_name(provider))
        .ok()
        .filter(|key| !key.is_empty())
    {
        return Ok(key);
    }
    Ok(Entry::new(SERVICE, provider)?.get_password()?)
}

/// Stores a key in the keyring; an empty key deletes it.
pub fn set(provider: &str, key: &str) -> Result<(), Error> {
    let entry = Entry::new(SERVICE, provider)?;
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

/// The variable of a provider, e.g. "my-claude" → `HANSEI_KEY_MY_CLAUDE`.
fn env_name(provider: &str) -> String {
    let plain = |c: char| {
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            c
        } else {
            '_'
        }
    };
    ENV_PREFIX
        .chars()
        .chain(provider.to_uppercase().chars().map(plain))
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
