use std::fmt::Display;

use crate::model::Model;
use crate::texts::TEXTS;

const GERMAN: &str = "de";

/// A text in a language; an unknown key shows itself.
pub fn text(lang: &str, key: &str, args: &[&dyn Display]) -> String {
    let Some((_, german, english)) = TEXTS.iter().find(|(name, ..)| *name == key) else {
        return key.to_owned();
    };
    let pattern = if lang == GERMAN { german } else { english };
    let mut parts = pattern.split("{}");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for (at, part) in parts.enumerate() {
        if let Some(arg) = args.get(at) {
            out.push_str(&arg.to_string());
        }
        out.push_str(part);
    }
    out
}

impl Model {
    pub fn t(&self, key: &str, args: &[&dyn Display]) -> String {
        text(&self.lang, key, args)
    }

    /// A counted thing: one of it has a text of its own, `<key>1`.
    pub fn n(&self, key: &str, count: usize, args: &[&dyn Display]) -> String {
        let single = format!("{key}1");
        let has_single = TEXTS.iter().any(|(name, ..)| *name == single);
        let key = if count == 1 && has_single {
            &single
        } else {
            key
        };
        let mut all: Vec<&dyn Display> = vec![&count];
        all.extend(args);
        self.t(key, &all)
    }

    /// A heading, in capitals.
    pub fn caps(&self, key: &str) -> String {
        self.t(key, &[]).to_uppercase()
    }
}
