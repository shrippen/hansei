//! What Hansei takes from the shared demo data.

use std::collections::BTreeMap;

use hansei_batch::{Author, Change, Scope, Source};
use hansei_config::{Provider, ProviderKind};
use serde::Deserialize;

use crate::Result;

const WORLD: &str = include_str!("../world.json");
const GERMAN: &str = "de";

/// A text in both languages, or one for both.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Text {
    Same(String),
    Each(BTreeMap<String, String>),
}

impl Default for Text {
    fn default() -> Self {
        Self::Same(String::new())
    }
}

impl Text {
    pub fn to(&self, lang: &str) -> &str {
        match self {
            Self::Same(text) => text,
            Self::Each(texts) => {
                let text = texts.get(lang).or_else(|| texts.get(GERMAN));
                text.map_or("", String::as_str)
            }
        }
    }
}

#[derive(Deserialize)]
struct Shared {
    it_docs: World,
}

/// The notes of the studio's IT, the batches on them and what the AI says.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct World {
    pub allow: Vec<String>,
    pub block: Vec<String>,
    pub required: BTreeMap<String, Vec<String>>,
    pub hosts: Vec<Host>,
    pub rulebook: NoteDef,
    pub agent: NoteDef,
    pub notes: Vec<NoteDef>,
    pub private: Vec<NoteDef>,
    pub batches: Vec<BatchDef>,
    pub conformity_history: Vec<f64>,
    pub reviewed_days: Vec<u32>,
    pub ai_script: AiScript,
    pub review: Review,
    pub providers: Vec<ProviderDef>,
    pub provider: String,
    pub local_only: Vec<String>,
    pub batch_spacing_min: i64,
}

impl World {
    pub fn load() -> Result<Self> {
        Ok(serde_json::from_str::<Shared>(WORLD)?.it_docs)
    }

    /// The old code names of the hosts and their names now.
    pub fn codenames(&self) -> BTreeMap<String, String> {
        let hosts = self.hosts.iter();
        hosts.map(|h| (h.old.clone(), h.name.clone())).collect()
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Host {
    pub name: String,
    pub old: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Review {
    pub field: String,
    pub days: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct NoteDef {
    pub path: String,
    pub content: Text,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct ProviderDef {
    name: String,
    kind: ProviderKind,
    model: String,
    base_url: String,
    fallback: String,
    local: bool,
}

impl ProviderDef {
    pub fn to_provider(&self) -> Provider {
        Provider {
            name: self.name.clone(),
            kind: self.kind.clone(),
            model: self.model.clone(),
            base_url: self.base_url.clone(),
            fallback: self.fallback.clone(),
            local: self.local,
            ..Provider::default()
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct BatchDef {
    pub id: String,
    pub source: Source,
    pub title: Text,
    pub topic: Text,
    pub instruction: Text,
    pub summary: Text,
    /// Accepted before the demo starts, `day` days from today.
    pub done: bool,
    pub day: i64,
    pub usage: Tokens,
    pub files: Vec<FileDef>,
    pub thread: Vec<MessageDef>,
    pub suggestions: Vec<SuggestionDef>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Tokens {
    #[serde(rename = "in")]
    pub input: u64,
    #[serde(rename = "out")]
    pub output: u64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct FileDef {
    pub path: String,
    pub summary: Text,
    /// The changes that are accepted already, by number.
    pub accept: Vec<usize>,
    pub versions: Vec<VersionDef>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct VersionDef {
    pub author: Author,
    pub note: String,
    /// Language → what is replaced by what.
    pub edits: BTreeMap<String, Vec<(String, String)>>,
    pub changes: BTreeMap<String, Vec<Change>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct MessageDef {
    pub role: Author,
    pub scope: Scope,
    pub path: String,
    /// The change it is about, by its number in the first version.
    pub hunk: usize,
    pub quick: String,
    pub question: bool,
    pub text: Text,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SuggestionDef {
    pub text: Text,
    pub count: usize,
}

/// The replies, topics and edits of the demo AI per kind of task.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct AiScript {
    pub replies: BTreeMap<String, Text>,
    pub topics: BTreeMap<String, Text>,
    pub secret_value: String,
    pub switch: Swap,
    /// One per language: the line that starts with `from` becomes `to`.
    pub borg: Vec<Swap>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Swap {
    pub from: String,
    pub to: String,
}
