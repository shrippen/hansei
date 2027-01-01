//! Your feedback and the revision it starts.

use std::collections::BTreeMap;

use hansei_agent::{Barred, Outcome, barred, revise};
use hansei_batch::{Author, Batch, Message, Scope, Status};
use hansei_llm::Provider;

use crate::tasks::{add_questions, add_sources, add_usage};
use crate::write::is_finished;
use crate::{Error, Event, FeedbackInput, Result, Service};

/// The note on a version that a revision made.
const REVISION_NOTE: &str = "feedback";

impl Service {
    /// Stores your message and lets the AI revise the batch.
    pub(crate) fn revise_batch(&self, input: FeedbackInput) -> Result<Message> {
        self.refuse_if_closed()?;
        let text = input.text.trim().to_owned();
        if text.is_empty() && input.quick.is_empty() {
            return Err(Error::text("empty feedback"));
        }
        let id = input.batch.clone();
        let wants_rule = input.remember;
        let (message, snapshot) = self.add_feedback(input, text.clone())?;
        self.publish(&Event::batch(&id));

        let provider = self.provider(&snapshot.provider);
        let allowed = provider.and_then(|provider| {
            self.within_limit(provider.as_ref())?;
            Ok(provider)
        });
        let provider = match allowed {
            Ok(provider) => provider,
            Err(error) => {
                let reason = Some(error.to_string());
                self.end_revision(&id, Outcome::default(), 0.0, reason);
                return Err(error);
            }
        };
        let (run, feedback) = (id.clone(), message.clone());
        self.start(&id, move |service, cancel| {
            let provider: &dyn Provider = provider.as_ref();
            let outcome = service.run_agent(&run, provider, cancel, |env| {
                revise(env, &snapshot, &feedback)
            });
            let error = service.run_error(&run, &outcome);
            let cost = service.record_cost(&run, provider, outcome.usage);
            service.end_revision(&run, outcome, cost, error);
        })?;

        if wants_rule {
            self.raise(self.rule_batch(&id, &text).map(drop));
        }
        Ok(message)
    }

    /// Puts your message into the thread and marks the batch as being revised. Returns the
    /// message and the batch as the AI run sees it, so the run never races with your
    /// decisions.
    fn add_feedback(&self, input: FeedbackInput, text: String) -> Result<(Message, Batch)> {
        let id = input.batch.as_str();
        let mut store = self.store();
        let before = store.get(id)?.clone();
        if self.is_running(id) {
            return Err(Error::Running);
        }
        self.check_barred(&before)?;

        let batch = store.get_mut(id)?;
        let message = batch.add_message(Message {
            role: Author::User,
            text,
            scope: input.scope,
            path: input.path,
            hunk: input.hunk,
            quick: input.quick,
            remember: input.remember,
            created: self.timestamp(),
            ..Message::default()
        });
        batch.revising = true;
        if matches!(batch.status, Status::Done | Status::Failed) {
            batch.status = Status::Review;
        }
        let suggestion = self.repeated(&store, &before, &message);
        store.get_mut(id)?.suggestions.extend(suggestion);
        if let Err(error) = self.save(&mut store, id) {
            *store.get_mut(id)? = before; // no run starts, so nothing may wait for one
            return Err(error);
        }
        Ok((message, store.get(id)?.clone()))
    }

    /// An error for a batch that must not go to its provider (any more).
    pub(crate) fn check_barred(&self, batch: &Batch) -> Result<()> {
        let Ok(provider) = self.provider(&batch.provider) else {
            return Ok(()); // nothing can be sent; the run reports it
        };
        match barred(&self.0.vault, provider.as_ref(), batch) {
            None => Ok(()),
            Some(Barred::Unknown) => Err(self.error("barredUnknown", &[])),
            Some(Barred::By(note)) => Err(self.error("barred", &[&note])),
        }
    }

    /// Asks for a new proposal for one change (or the whole file if `hunk` is empty).
    pub(crate) fn ask_again(&self, id: &str, path: &str, hunk: &str) -> Result<Message> {
        self.revise_batch(FeedbackInput {
            batch: id.to_owned(),
            scope: if hunk.is_empty() {
                Scope::File
            } else {
                Scope::Hunk
            },
            path: path.to_owned(),
            hunk: hunk.to_owned(),
            text: self.text("regenerate", &[]),
            ..FeedbackInput::default()
        })
    }

    /// Stores the outcome of a revision.
    fn end_revision(&self, id: &str, outcome: Outcome, cost: f64, error: Option<String>) {
        let mut store = self.store();
        let Ok(batch) = store.get_mut(id) else {
            return;
        };
        add_usage(batch, outcome.usage, cost);
        add_sources(batch, outcome.sources.iter().map(String::as_str));
        batch.revising = false;
        batch.progress.clear();
        batch.error.clear();
        batch.updated = self.timestamp();

        let before = version_counts(batch);
        let has_proposals = !outcome.proposals.is_empty();
        self.add_proposals(batch, outcome.proposals, Author::Ai, REVISION_NOTE);
        let mut created = version_counts(batch);
        created.retain(|path, n| *n > before.get(path).copied().unwrap_or(0));
        add_questions(batch, outcome.questions);

        let reply = match &error {
            Some(error) => self.text("failed", &[error]),
            None if outcome.reply.is_empty() && has_proposals => self.text("revisedReply", &[]),
            None => outcome.reply,
        };
        let mut messages = Vec::new();
        if !reply.is_empty() {
            messages.push((Author::Ai, reply));
        }
        if error.is_none() {
            messages.push((Author::System, self.round_summary(batch, &created)));
        }
        for (role, text) in messages {
            batch.add_message(Message {
                role,
                text,
                versions: created.clone(),
                ..Message::default()
            });
        }
        if is_finished(batch) {
            batch.status = Status::Done;
        }
        self.raise(self.save(&mut store, id));
        self.publish(&Event::batch(id));
    }

    /// Says what a round changed, e.g.
    /// "v3 · Nextcloud.md: 2 Änderungen · Invoice Ninja.md unverändert".
    fn round_summary(&self, batch: &Batch, created: &BTreeMap<String, usize>) -> String {
        if created.is_empty() {
            return self.text("noNewVersion", &[]);
        }
        let parts: Vec<String> = batch
            .files
            .iter()
            .map(|file| {
                let name = base_name(&file.path);
                match created.get(&file.path) {
                    Some(n) => self.text("newVersion", &[n, &name, &file.diff().hunks.len()]),
                    None => self.text("unchangedFile", &[&name]),
                }
            })
            .collect();
        parts.join(" · ")
    }
}

/// How many versions each file has.
fn version_counts(batch: &Batch) -> BTreeMap<String, usize> {
    let count = |file: &hansei_batch::File| (file.path.clone(), file.versions.len());
    batch.files.iter().map(count).collect()
}

/// The last part of a path, e.g. "IT/Design.md" → "Design.md".
pub(crate) fn base_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

/// The folder of a path; "." for a note at the top.
pub(crate) fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(folder, _)| folder)
}
