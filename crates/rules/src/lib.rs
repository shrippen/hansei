//! Checks notes against the conventions that need no AI and loads the rulebook notes
//! (e.g. IT/Design.md) that the AI must follow.

mod book;
mod checks;
mod model;
#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, HashSet};

use hansei_config::{Config, check_on};
use hansei_vault::{Note, Vault};
use jiff::{Timestamp, Zoned};

pub use book::{Book, Reader, quoted, rulebook};
use checks::Codename;
pub use checks::{outside_links, word_re};
pub use model::{Finding, Id, ORDER, Report, Summary};

const DEPRECATED_KEY: &str = "deprecated";

/// Runs all enabled checks over the allowed notes.
pub fn check(vault: &Vault, config: &Config, now: &Zoned) -> Report {
    let checker = Checker {
        vault,
        config,
        names: checks::compile_names(&config.checks.codenames),
        now: now.timestamp(),
    };
    let books: HashSet<&str> = config.rule_files().into_iter().collect();

    let mut findings = Vec::new();
    let (mut notes, mut dirty) = (0, 0);
    for note in vault.notes() {
        let Some(content) = vault.content(&note.path) else {
            continue;
        };
        notes += 1;
        let kind = if books.contains(note.path.as_str()) {
            NoteKind::Rulebook
        } else {
            NoteKind::Plain
        };
        let found = checker.note(&note, &content, kind);
        if !found.is_empty() {
            dirty += 1;
        }
        findings.extend(found);
    }

    let clean = notes - dirty;
    Report {
        summary: summarize(&findings),
        findings,
        notes,
        clean,
        conformity: if notes > 0 {
            clean as f64 / notes as f64
        } else {
            0.0
        },
        checked: now.timestamp(),
    }
}

/// Rulebooks name the old code names on purpose.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NoteKind {
    Plain,
    Rulebook,
}

/// What one run needs for every note.
struct Checker<'a> {
    vault: &'a Vault,
    config: &'a Config,
    names: Vec<Codename>,
    now: Timestamp,
}

impl Checker<'_> {
    fn note(&self, note: &Note, content: &str, kind: NoteKind) -> Vec<Finding> {
        let settings = &self.config.checks;
        let lines: Vec<&str> = content.split('\n').collect();
        let mut out = Vec::new();

        if check_on(settings.secrets) {
            out.extend(checks::secrets(&note.path, content, &lines));
        }
        // Deprecated notes are history: only secrets and dead links still matter there.
        if !is_deprecated(note) {
            if kind == NoteKind::Plain {
                out.extend(checks::codenames(&note.path, &lines, &self.names));
            }
            out.extend(checks::required(
                note,
                self.config.required_keys(&note.path),
            ));
            out.extend(checks::review(
                note,
                &settings.review_field,
                settings.review_days,
                self.now,
            ));
        }
        if check_on(settings.dead_links) {
            out.extend(checks::dead_links(self.vault, note, &lines));
        }
        if check_on(settings.compose_copies) {
            out.extend(checks::compose_copies(&note.path, &lines));
        }
        out
    }
}

fn is_deprecated(note: &Note) -> bool {
    note.front
        .get(DEPRECATED_KEY)
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

/// Counts per rule, in display order; rules without findings are left out.
fn summarize(findings: &[Finding]) -> Vec<Summary> {
    let row = |rule: Id| {
        let of_rule = findings.iter().filter(move |f| f.rule == rule.as_str());
        let count = of_rule.clone().count();
        let paths: BTreeSet<&str> = of_rule.map(|f| f.path.as_str()).collect();
        (count > 0).then(|| Summary {
            rule: rule.as_str().to_owned(),
            count,
            paths: paths.into_iter().map(str::to_owned).collect(),
        })
    };
    ORDER.into_iter().filter_map(row).collect()
}
