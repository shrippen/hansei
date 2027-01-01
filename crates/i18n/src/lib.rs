//! The few texts the core itself produces (thread notes, toasts, errors shown to people).
//! UIs translate their own strings.

use std::env;
use std::fmt::Display;

mod catalog;
#[cfg(test)]
mod tests;

use catalog::CATALOG;

const GERMAN: &str = "de";
const ENGLISH: &str = "en";

// Where the language comes from when the config names none, in this order.
const LOCALE_VARS: [&str; 4] = ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"];

const PLACEHOLDER: &str = "{}";

/// "de" or "en" from the config value or the environment.
pub fn lang(configured: &str) -> &'static str {
    let from_env = LOCALE_VARS.iter().filter_map(|name| env::var(name).ok());

    std::iter::once(configured.to_owned())
        .chain(from_env)
        .find_map(|value| known(&value))
        .unwrap_or(ENGLISH)
}

// The supported language a locale starts with, e.g. "de_DE.UTF-8" is "de".
fn known(locale: &str) -> Option<&'static str> {
    let locale = locale.to_lowercase();
    [GERMAN, ENGLISH]
        .into_iter()
        .find(|lang| locale.starts_with(lang))
}

/// A catalog text with its "{}" filled in order; an unknown key is returned as it is.
/// Numbers with a fixed precision are formatted by the caller, e.g. `format!("{sum:.2}")`.
pub fn t(lang: &str, key: &str, args: &[&dyn Display]) -> String {
    let Some((_, de, en)) = CATALOG.iter().find(|entry| entry.0 == key) else {
        return key.to_owned();
    };

    fill(if lang == GERMAN { de } else { en }, args)
}

// Fills the template piece by piece, so an argument holding "{}" stays as it is.
// A placeholder without an argument remains, surplus arguments are dropped.
fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut pieces = template.split(PLACEHOLDER);
    let mut out = pieces.next().unwrap_or_default().to_owned();
    let mut args = args.iter();

    for piece in pieces {
        match args.next() {
            Some(arg) => out.push_str(&arg.to_string()),
            None => out.push_str(PLACEHOLDER),
        }
        out.push_str(piece);
    }
    out
}
