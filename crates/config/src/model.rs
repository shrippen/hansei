//! The settings file as types. Empty values are left out when it is written, and an empty
//! entry (`allow:`) reads as the default.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::de::IntoDeserializer;
use serde::{Deserialize, Deserializer, Serialize};

/// The three visual styles; System (the platform theme) is the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    #[default]
    System,
    KanteLight,
    Kante,
}

/// Selects the client for a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Anthropic,
    /// Any OpenAI-compatible endpoint (Ollama, LM Studio, …).
    OpenAi,
    /// Only in demo builds.
    Demo,
    /// Anything else, also a missing kind. Only this provider cannot be used; it must never
    /// pass for one of the others, or notes could go to the wrong place.
    #[serde(untagged)]
    Other(String),
}

impl ProviderKind {
    /// The name as in the settings file.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Demo => "demo",
            Self::Other(name) => name,
        }
    }
}

impl Default for ProviderKind {
    fn default() -> Self {
        Self::Other(String::new())
    }
}

/// One configured AI backend.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Provider {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub kind: ProviderKind,
    #[serde(deserialize_with = "or_default")]
    pub model: String,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub base_url: String,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub fallback: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub local: bool,
    /// Price per million input tokens, 0: unknown.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub price_in: f64,
    /// Price per million output tokens, 0: unknown.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub price_out: f64,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub currency: String,
}

/// Ties a folder to the notes that hold its conventions (e.g. IT → IT/Design.md).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rulebook {
    #[serde(deserialize_with = "or_default")]
    pub folder: String,
    /// Without an entry the default rules apply, an empty list means no rules.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<String>>,
}

/// The rule checks that run without AI.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Checks {
    /// Old name → replacement ("" = unknown).
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub codenames: BTreeMap<String, String>,
    /// Folder → required frontmatter keys.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub required: BTreeMap<String, Vec<String>>,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub review_field: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub review_days: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secrets: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dead_links: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compose_copies: Option<bool>,
}

/// The dashboard that compares the notes with the compose files; its token is in the keyring.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Andon {
    /// E.g. "https://andon.lan"; empty: not used.
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub url: String,
    /// Note that shows how a new service note looks, e.g. "IT/Vorlagen/Dienst.md".
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub template: String,
}

/// The whole settings file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(deserialize_with = "or_default")]
    pub vault: String,
    #[serde(deserialize_with = "or_default")]
    pub allow: Vec<String>,
    #[serde(deserialize_with = "or_default")]
    pub block: Vec<String>,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub local_only: Vec<String>,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub default_rules: Vec<String>,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub rulebooks: Vec<Rulebook>,
    #[serde(deserialize_with = "or_default")]
    pub checks: Checks,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub provider: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Vec::is_empty")]
    pub providers: Vec<Provider>,
    #[serde(deserialize_with = "style")]
    pub style: Style,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub language: String,
    #[serde(deserialize_with = "amount", skip_serializing_if = "is_default")]
    pub max_batch_files: usize,
    #[serde(deserialize_with = "amount", skip_serializing_if = "is_default")]
    pub max_turns: usize,
    /// Most the AI may cost per month and currency; 0: no limit.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub month_limit: f64,
    #[serde(
        deserialize_with = "or_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub import_queue: String,
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub andon: Andon,
    /// true: never ask for a newer release.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "is_default")]
    pub no_update_check: bool,

    #[serde(skip)]
    pub(crate) path: PathBuf,
}

/// Reads `key:` without a value as the default, not as an error.
fn or_default<'de, D, T>(source: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(source)?.unwrap_or_default())
}

/// Reads an empty name as the default.
fn style<'de, D: Deserializer<'de>>(source: D) -> Result<Style, D::Error> {
    match or_default::<D, String>(source)? {
        name if name.is_empty() => Ok(Style::default()),
        name => Style::deserialize(name.into_deserializer()),
    }
}

/// A number of things. Less than none reads as 0, which means the default.
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn amount<'de, D: Deserializer<'de>>(source: D) -> Result<usize, D::Error> {
    or_default(source).map(|number: f64| number as usize)
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
