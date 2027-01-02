//! Turns a task or a piece of feedback into proposals, using a provider with tools that read
//! the vault. It never writes to the vault and never touches batches; the service applies the
//! outcome.
//!
//! ```text
//! task/feedback ─▶ prompt + rulebook ─▶ model ⇄ tools (list, search, read, backlinks)
//!                                          └─▶ propose_edit / ask_user / finish ─▶ Outcome
//! ```

mod prompts;
mod run;
mod specs;
#[cfg(test)]
mod tests;
mod tools;

use std::fmt::Write as _;

use hansei_batch::{Batch, Change, Decision, File, FileStatus, Message, Scope};
use hansei_config::Config;
use hansei_llm::{Cancel, Event, Provider, Usage};
use hansei_redact::Redactor;
use hansei_rules::{Reader, quoted};
use hansei_vault::Vault;
use jiff::Zoned;

use prompts::{Frame, Round};
use run::{Goal, Run};

/// What one run may use.
pub struct Env<'a> {
    pub vault: &'a Vault,
    pub config: &'a Config,
    pub provider: &'a dyn Provider,
    /// Language for titles and replies, e.g. "de".
    pub lang: &'a str,
    pub now: Zoned,
    pub cancel: &'a Cancel,
    pub on_event: &'a dyn Fn(Event),
}

/// The new full content of one note.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub path: String,
    pub content: String,
    pub summary: String,
    pub changes: Vec<Change>,
    /// The vault content the model read.
    pub base: String,
    pub exists: bool,
}

/// Everything a run produced, also one that failed.
#[derive(Debug, Default)]
pub struct Outcome {
    pub title: String,
    pub topic: String,
    pub summary: String,
    pub reply: String,
    pub proposals: Vec<Proposal>,
    pub questions: Vec<String>,
    pub found: Vec<Found>,
    /// Notes whose text the model got through a tool.
    pub sources: Vec<String>,
    pub usage: Usage,
    pub error: Option<Error>,
}

/// A note a find-only run reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The model finished without proposals or questions.
    #[error("agent: no proposals")]
    Nothing,
    #[error(transparent)]
    Provider(#[from] hansei_llm::Error),
    #[error(transparent)]
    Vault(#[from] hansei_vault::Error),
}

/// Runs a new task: find the affected notes and propose edits.
pub fn create(env: &Env, instruction: &str, scope: &[String]) -> Outcome {
    let run = Run::new(env, scope, Goal::Propose);
    let task = run.redactor.redact(instruction);
    let prompt = prompts::create(&frame(env, scope), env.config.max_batch_files, &task);
    run.finish(&prompt)
}

/// Lists the notes a task concerns without proposing any change.
pub fn find(env: &Env, instruction: &str, scope: &[String]) -> Outcome {
    let run = Run::new(env, scope, Goal::Find);
    let task = run.redactor.redact(instruction);
    let prompt = prompts::find(&frame(env, scope), &task);
    run.finish(&prompt)
}

/// Applies feedback to an existing batch.
pub fn revise(env: &Env, batch: &Batch, feedback: &Message) -> Outcome {
    let mut run = Run::new(env, &batch.scope, Goal::Revise(batch));
    let mut files = String::new();
    for file in &batch.files {
        match describe(&mut run, file) {
            Ok(text) => files.push_str(&text),
            Err(error) => {
                return Outcome {
                    error: Some(error.into()),
                    ..Outcome::default()
                };
            }
        }
    }
    let mut thread = String::new();
    for message in &batch.thread {
        let text = run.redactor.redact(&message.text);
        let _ = writeln!(
            thread,
            "[{}{}] {text}",
            message.role.as_str(),
            place(message)
        );
    }

    let round = Round {
        task: run.redactor.redact(&batch.instruction),
        files,
        thread,
        place: place(feedback),
        quick: quick(feedback),
        feedback: run.redactor.redact(&feedback.text),
    };
    let prompt = prompts::revise(&frame(env, &batch.scope), &round);
    run.finish(&prompt)
}

/// A note of the batch for the prompt: what is proposed and, once written or if you changed
/// it since, the note as it is.
fn describe(run: &mut Run, file: &File) -> Result<String, hansei_vault::Error> {
    let (path, status) = (&file.path, file.status.as_str());
    let shown = quoted(path);
    run.remember(path, &file.base, file.exists);
    if run.is_withheld(path) {
        return Ok(format!(
            "<file path={shown} status=\"{status}\">not for this model; leave it</file>\n"
        ));
    }

    let mut texts = String::new();
    if file.status != FileStatus::Applied {
        texts = tagged("proposed_content", &run.redactor.redact(file.content()));
    }
    if matches!(file.status, FileStatus::Applied | FileStatus::Open) {
        let current = run.env.vault.read(path)?;
        let exists = current.is_some();
        let current = current.unwrap_or_default();
        let is_changed = exists != file.exists || current != file.base;
        if file.status == FileStatus::Applied || is_changed {
            // What comes now builds on the note as it is.
            texts += &tagged("current_note", &run.redactor.redact(&current));
            run.remember(path, &current, exists);
            run.add_source(path);
        }
    }
    let decisions = decisions(file, &run.redactor);
    Ok(format!(
        "<file path={shown} status=\"{status}\">\n{texts}<decisions>\n{decisions}</decisions>\n</file>\n"
    ))
}

fn tagged(tag: &str, text: &str) -> String {
    format!("<{tag}>\n{text}\n</{tag}>\n")
}

/// Why a batch must stay on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Barred {
    /// This note is blocked, for local models only or no longer at its place (it may be in
    /// such a folder now).
    By(String),
    /// Nobody knows which notes the batch quotes.
    Unknown,
}

/// Whether a batch must stay on this machine because of a note whose text it holds: all the
/// AI wrote may quote that note.
///
/// ```text
/// read A, B → proposal for C, question    B moves to a blocked folder → barred by B
/// ```
pub fn barred(vault: &Vault, provider: &dyn Provider, batch: &Batch) -> Option<Barred> {
    if provider.is_local() {
        return None;
    }
    let Some(sources) = &batch.sources else {
        return Some(Barred::Unknown);
    };

    let is_withheld = |path: &str| !vault.allowed(path) || vault.is_local_only(path);
    let is_gone = |path: &str| !matches!(vault.read(path), Ok(Some(_)));
    let source = sources.iter().find(|p| is_withheld(p) || is_gone(p));
    // A new note is not a source, but its folder and place count too.
    let own = || {
        let barring = |f: &&File| is_withheld(&f.path) || !f.journal.is_empty() && is_gone(&f.path);
        batch.files.iter().find(barring).map(|f| &f.path)
    };
    source.or_else(own).cloned().map(Barred::By)
}

/// Which rule notes the provider may get.
pub fn reader_of(provider: &dyn Provider) -> Reader {
    if provider.is_local() {
        Reader::LocalModel
    } else {
        Reader::ExternalModel
    }
}

/// Your decisions on the current version, for the model. The lines are hidden as part of their
/// text: on its own, one of a private key looks harmless.
fn decisions(file: &File, redactor: &Redactor) -> String {
    let old_lines = redactor.redact_lines(&file.base);
    let new_lines = redactor.redact_lines(file.content());
    let shown = |lines: &[String], start: usize, count: usize| {
        let lines = lines.iter().skip(start).take(count);
        let lines: Vec<&str> = lines.map(|line| line.trim_end_matches('\r')).collect();
        quoted(&lines.join("\n"))
    };

    let mut out = String::new();
    for hunk in &file.diff().hunks {
        let decision = file.decision(&hunk.id);
        if decision == Decision::Pending {
            continue;
        }
        let old = shown(&old_lines, hunk.old_start, hunk.old_lines.len());
        let new = shown(&new_lines, hunk.new_start, hunk.new_lines.len());
        let _ = write!(out, "- {}: {old} → {new}", decision.as_str());
        if let Some(reason) = file.reasons.get(&hunk.id).filter(|r| !r.is_empty()) {
            let _ = write!(out, " (reason: {})", redactor.redact(reason));
        }
        out.push('\n');
    }
    out
}

fn place(message: &Message) -> String {
    match message.scope {
        Scope::File => format!(" on file {}", message.path),
        Scope::Hunk => format!(" on a change in {} (hunk {})", message.path, message.hunk),
        Scope::Batch => String::new(),
    }
}

fn quick(message: &Message) -> String {
    if message.quick.is_empty() {
        return String::new();
    }
    format!("Quick reason: {}\n", message.quick)
}

fn frame(env: &Env, scope: &[String]) -> Frame {
    let folders = if scope.is_empty() {
        &env.config.allow
    } else {
        scope
    };
    Frame {
        today: env.now.date().to_string(),
        folders: folders.join(", "),
        language: if env.lang.starts_with("en") {
            "English"
        } else {
            "German"
        },
    }
}
