//! The rulebook: the rule notes the AI gets with its task.

use std::collections::HashSet;

use hansei_config::Config;
use hansei_redact::Redactor;
use hansei_vault::Vault;
use serde::{Deserialize, Serialize};

/// The combined rulebook for a set of folders.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Book {
    pub files: Vec<String>,
    #[serde(skip)]
    pub text: String,
}

/// The model that gets the rulebook.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reader {
    LocalModel,
    /// Never sees notes for local models only.
    ExternalModel,
}

/// Loads the rule notes for the given folders, each once, in config order; no folders means
/// all allowed ones.
pub fn rulebook(vault: &Vault, config: &Config, folders: &[String], reader: Reader) -> Book {
    let folders = if folders.is_empty() {
        &config.allow
    } else {
        folders
    };

    let mut book = Book::default();
    let mut seen = HashSet::new();
    for file in folders.iter().flat_map(|f| config.rulebook_files(f)) {
        if !seen.insert(file) {
            continue;
        }
        let path = quoted(file);
        if reader == Reader::ExternalModel && vault.is_local_only(file) {
            book.text.push_str(&format!(
                "<rulebook path={path}>withheld, only for local models</rulebook>\n"
            ));
            continue;
        }
        let Ok(text) = vault.read_rule(file) else {
            continue;
        };
        book.files.push(file.clone());
        let text = Redactor::new().redact(&text);
        book.text
            .push_str(&format!("<rulebook path={path}>\n{text}\n</rulebook>\n"));
    }
    book
}

/// A text in quotes for a prompt. `{:?}` would also escape the combining marks of a decomposed
/// "ü" or an emoji, and the model could not ask for a note by its name.
#[must_use]
pub fn quoted(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        if matches!(c, '"' | '\\') || c.is_control() {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out.push('"');
    out
}
