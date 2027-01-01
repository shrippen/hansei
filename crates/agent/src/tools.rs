//! What the tools do. They read the vault and collect proposals; nothing is written.

use std::collections::HashMap;
use std::fmt::Write as _;

use hansei_batch::{Change, FileStatus};
use hansei_config::within;
use hansei_llm::{ToolSpec, Tools, without_nulls};
use hansei_vault::check_path;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::run::{Base, Run};
use crate::{Found, Proposal, specs};

const LIST_LIMIT: usize = 400;
const SEARCH_LIMIT: usize = 60;
/// Stays below the cap for tool results, so the model always sees a note in full; an edit
/// based on a cut note would drop its tail.
const MAX_NOTE: usize = 150_000;

const WITHHELD: &str = "this note must not be sent to this model; leave it unchanged";
const LOCAL_ONLY: &str = "this note may only be sent to a local model; leave it unchanged";

type Answer = Result<String, String>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Edit {
    path: String,
    content: String,
    summary: String,
    changes: Vec<Change>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Ending {
    title: String,
    topic: String,
    summary: String,
    reply: String,
}

/// The short inputs of the other tools.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Words {
    path: String,
    folder: String,
    query: String,
    reason: String,
    question: String,
}

impl Tools for Run<'_> {
    fn specs(&self) -> Vec<ToolSpec> {
        specs::specs(self.goal)
    }

    fn call(&mut self, name: &str, input: &Map<String, Value>) -> Answer {
        match name {
            specs::PROPOSE_EDIT => return self.propose_edit(parse(input)?),
            specs::FINISH => return self.end(&parse(input)?),
            _ => {}
        }
        let words: Words = parse(input)?;
        let path = words.path.trim();
        match name {
            specs::LIST_NOTES => Ok(self.list_notes(words.folder.trim_matches('/'))),
            specs::SEARCH => Ok(self.search(&words.query, words.folder.trim_matches('/'))),
            specs::READ_NOTE => self.read_note(path),
            specs::BACKLINKS => Ok(self.backlinks(path)),
            specs::READ_PROPOSAL => self.read_proposal(path),
            specs::REPORT_NOTE => self.report_note(path, words.reason.trim()),
            specs::ASK_USER => self.ask_user(words.question.trim()),
            _ => Err(format!("unknown tool {name:?}")),
        }
    }
}

/// Reads the input of a tool; a field that is null counts as missing.
fn parse<T: DeserializeOwned>(input: &Map<String, Value>) -> Result<T, String> {
    let given = without_nulls(Value::Object(input.clone()));
    serde_json::from_value(given).map_err(|error| error.to_string())
}

impl Run<'_> {
    fn list_notes(&self, folder: &str) -> String {
        let mut out = String::new();
        let notes = self.env.vault.notes();
        let concerned = notes
            .iter()
            .filter(|note| self.in_scope(&note.path) && within(&note.path, folder));
        for (n, note) in concerned.enumerate() {
            if n == LIST_LIMIT {
                out.push_str("… more notes, narrow the folder\n");
                break;
            }
            let _ = writeln!(out, "{} ({} bytes)", note.path, note.size);
        }
        if out.is_empty() {
            return "no notes in scope for this folder".to_owned();
        }
        out
    }

    pub(crate) fn search(&mut self, query: &str, folder: &str) -> String {
        let folders = if folder.is_empty() {
            self.scope.to_vec()
        } else {
            vec![folder.to_owned()]
        };
        let mut hits = self.env.vault.search(query, &folders, 0);
        hits.retain(|hit| self.in_scope(&hit.path) && !self.is_external(&hit.path));

        // A line is hidden as part of its note: on its own, one of a private key looks harmless.
        let mut notes: HashMap<&str, Vec<String>> = HashMap::new();
        let mut out = String::new();
        for (n, hit) in hits.iter().enumerate() {
            if n == SEARCH_LIMIT {
                out.push_str("… more hits, refine the query\n");
                break;
            }
            self.add_source(&hit.path);
            let lines = notes.entry(&hit.path).or_insert_with(|| {
                let content = self.env.vault.content(&hit.path).unwrap_or_default();
                self.redactor.redact_lines(&content)
            });
            let text = lines.get(hit.line - 1).map_or("", |line| line.trim());
            let _ = writeln!(out, "{}:{}: {text}", hit.path, hit.line);
        }
        if !out.is_empty() {
            return out;
        }
        let skipped_some = !self.env.config.local_only.is_empty() && !self.env.provider.is_local();
        if skipped_some {
            return "no hits; notes for local models only were not searched, so ask the reviewer before you call something missing".to_owned();
        }
        "no hits".to_owned()
    }

    /// The path, if the run may read and change this note.
    fn check_access(&self, path: &str) -> Result<(), String> {
        if !self.in_scope(path) {
            return Err(format!("{path} is outside the folders in scope"));
        }
        if self.is_external(path) {
            return Err(LOCAL_ONLY.to_owned());
        }
        Ok(())
    }

    pub(crate) fn read_note(&mut self, path: &str) -> Answer {
        self.check_access(path)?;
        let content = self
            .env
            .vault
            .read(path)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("{path} does not exist"))?;
        if content.len() > MAX_NOTE {
            return Err(format!(
                "{path} is too large to edit safely ({} bytes); leave it unchanged",
                content.len()
            ));
        }

        self.add_source(path);
        // In a revision the base stays what the proposal was made for.
        if self.batch().is_none() || !self.read.contains_key(path) {
            self.remember(path, &content, true);
        }
        Ok(self.redactor.redact(&self.read[path].content))
    }

    fn read_proposal(&self, path: &str) -> Answer {
        if self.is_withheld(path) {
            return Err(WITHHELD.to_owned());
        }
        if let Some((_, proposal)) = self.proposals.get(path) {
            return Ok(self.redactor.redact(&proposal.content));
        }
        let file = self
            .batch()
            .and_then(|batch| batch.file(path))
            .ok_or_else(|| format!("{path} is not part of this batch"))?;
        Ok(self.redactor.redact(file.content()))
    }

    fn backlinks(&self, path: &str) -> String {
        let mut links = self.env.vault.backlinks(path);
        links.retain(|link| self.in_scope(link));
        if links.is_empty() {
            return "no backlinks in scope".to_owned();
        }
        links.join("\n")
    }

    fn propose_edit(&mut self, edit: Edit) -> Answer {
        let path = edit.path.trim();
        if check_path(path).is_err() {
            return Err(format!(
                "{path}: not a valid note path (relative, ends in .md)"
            ));
        }
        self.check_access(path)?;
        if self.is_rejected(path) {
            return Err(format!(
                "the reviewer rejected the changes to {path} as a whole; leave it and say so in your reply"
            ));
        }
        self.ensure_base(path)?;

        if self.redactor.has_unknown(&edit.content) {
            return Err("the content contains a secret placeholder that does not exist; keep placeholders exactly as read".to_owned());
        }
        let content = self.redactor.restore(&edit.content);
        let Base {
            content: base,
            exists,
        } = &self.read[path];
        if !hansei_diff::compare(base, &content).changed() {
            return Err(
                "the content has no changes compared to the note; nothing to propose".to_owned(),
            );
        }
        let limit = self.env.config.max_batch_files;
        if !self.proposals.contains_key(path) && self.batch_size() >= limit {
            return Err(format!(
                "the batch already has {limit} notes, the limit; finish instead"
            ));
        }

        let restored = |change: Change| Change {
            before: self.redactor.restore(&change.before),
            after: self.redactor.restore(&change.after),
            ..change
        };
        let proposal = Proposal {
            path: path.to_owned(),
            content,
            summary: edit.summary,
            changes: edit.changes.into_iter().map(restored).collect(),
            base: base.clone(),
            exists: *exists,
        };
        let next = self.proposals.len();
        let order = self.proposals.get(path).map_or(next, |(order, _)| *order);
        self.proposals.insert(path.to_owned(), (order, proposal));
        let name = path.rsplit('/').next().unwrap_or(path);
        Ok(format!("proposal for {path} stored ({name})"))
    }

    /// An existing note must have been read first, so the proposal is based on its content;
    /// a new one starts empty.
    fn ensure_base(&mut self, path: &str) -> Result<(), String> {
        if self.read.contains_key(path) {
            return Ok(());
        }
        match self.env.vault.read(path) {
            Err(error) => Err(error.to_string()),
            Ok(Some(_)) => Err(format!(
                "read {path} with read_note before proposing a change"
            )),
            Ok(None) => {
                self.remember(path, "", false);
                Ok(())
            }
        }
    }

    /// Whether the reviewer turned down this note of the batch as a whole.
    fn is_rejected(&self, path: &str) -> bool {
        self.batch()
            .and_then(|batch| batch.file(path))
            .is_some_and(|file| matches!(file.status, FileStatus::Skipped | FileStatus::Undone))
    }

    /// The notes of the batch after this run: those it has and the new proposals.
    fn batch_size(&self) -> usize {
        let files = self.batch().map_or(&[][..], |batch| &batch.files);
        let others = files
            .iter()
            .filter(|file| !self.proposals.contains_key(&file.path));
        self.proposals.len() + others.count()
    }

    fn report_note(&mut self, path: &str, reason: &str) -> Answer {
        if !self.in_scope(path) {
            return Err(format!("{path} is outside the folders in scope"));
        }
        if self.out.found.iter().any(|found| found.path == path) {
            return Ok("already reported".to_owned());
        }
        self.out.found.push(Found {
            path: path.to_owned(),
            reason: self.redactor.restore(reason),
        });
        Ok("reported".to_owned())
    }

    fn ask_user(&mut self, question: &str) -> Answer {
        if question.is_empty() {
            return Err("empty question".to_owned());
        }
        let question = self.redactor.restore(question);
        self.out.questions.push(question);
        Ok("question stored; the reviewer answers later. Continue with what is clear, then finish.".to_owned())
    }

    fn end(&mut self, ending: &Ending) -> Answer {
        ending.title.trim().clone_into(&mut self.out.title);
        ending.topic.trim().clone_into(&mut self.out.topic);
        self.out.summary = self.redactor.restore(ending.summary.trim());
        self.out.reply = self.redactor.restore(ending.reply.trim());
        Ok("done".to_owned())
    }
}
