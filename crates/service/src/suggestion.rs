//! Rules from feedback you gave several times.

use std::collections::HashSet;

use hansei_batch::{Author, Batch, Message, Source, Store, Suggestion, SuggestionStatus, new_id};

use crate::feedback::folder_of;
use crate::tasks::origin;
use crate::{BatchSummary, Error, Event, Result, Service, TaskInput, Verdict};

/// Similar feedback this often suggests a rule.
const REPEATS: usize = 3;
const SIMILARITY: f64 = 0.5;
const MIN_WORD: usize = 4;
/// The topic of a batch that changes a rulebook.
const TOPIC: &str = "Regeln";

impl Service {
    /// A rule suggestion when you gave similar feedback several times. `batch` is the batch
    /// before the message.
    pub(crate) fn repeated(
        &self,
        store: &Store,
        batch: &Batch,
        message: &Message,
    ) -> Option<Suggestion> {
        let words = word_set(&message.text);
        if words.is_empty() || message.remember {
            return None;
        }
        let is_similar = |text: &str| overlap(&words, &word_set(text)) >= SIMILARITY;
        let count = store
            .all()
            .into_iter()
            .flat_map(|batch| &batch.thread)
            .filter(|m| m.role == Author::User && (m.id == message.id || is_similar(&m.text)))
            .count();
        let is_known = batch
            .suggestions
            .iter()
            .any(|known| is_similar(&known.text));
        if count < REPEATS || is_known {
            return None;
        }
        Some(Suggestion {
            id: new_id(),
            text: message.text.clone(),
            count,
            target: self.rule_file(&batch.scope).unwrap_or_default(),
            ..Suggestion::default()
        })
    }

    /// Accepts (creates a rule batch) or dismisses a rule suggestion.
    pub(crate) fn judge_suggestion(
        &self,
        id: &str,
        suggestion: &str,
        verdict: Verdict,
    ) -> Result<Option<BatchSummary>> {
        let status = match verdict {
            Verdict::Accept => SuggestionStatus::Accepted,
            Verdict::Dismiss => SuggestionStatus::Dismissed,
        };
        let text = self.mark_suggestion(id, suggestion, status)?;
        if verdict == Verdict::Dismiss {
            self.publish(&Event::batch(id));
            return Ok(None);
        }
        let started = self.rule_batch(id, &text);
        if started.is_err() {
            // Offer the rule again: its run did not start, e.g. at the monthly limit.
            let reopened = self.mark_suggestion(id, suggestion, SuggestionStatus::Open);
            self.raise(reopened.map(drop));
        }
        started.map(Some)
    }

    /// Sets the status of a suggestion and returns its text. If that cannot be saved,
    /// it is still open and can be tried again.
    fn mark_suggestion(
        &self,
        id: &str,
        suggestion: &str,
        status: SuggestionStatus,
    ) -> Result<String> {
        let mut store = self.store();
        let batch = store.get_mut(id)?;
        let before = batch.clone();
        let found = batch.suggestions.iter_mut().find(|s| s.id == suggestion);
        let Some(found) = found.filter(|s| !s.text.is_empty()) else {
            return Err(Error::text("unknown suggestion"));
        };
        found.status = status;
        let text = found.text.clone();
        if let Err(error) = self.save(&mut store, id) {
            if status != SuggestionStatus::Open {
                *store.get_mut(id)? = before;
            }
            return Err(error);
        }
        Ok(text)
    }

    /// Lets the AI add a convention to the rulebook of the batch's folder, as its own batch.
    pub(crate) fn rule_batch(&self, from: &str, text: &str) -> Result<BatchSummary> {
        let (mut scope, provider, sources) = {
            let store = self.store();
            let batch = store.get(from)?;
            self.check_barred(batch)?;
            let mut scope = batch.scope.clone();
            if let Some(first) = batch.files.first().filter(|_| scope.is_empty()) {
                scope.push(folder_of(&first.path).to_owned());
            }
            (scope, batch.provider.clone(), drawn(batch))
        };

        let Some(file) = self.rule_file(&scope) else {
            return Err(self.error("noRulebook", &[]));
        };
        scope = vec![folder_of(&file).to_owned()];
        let input = TaskInput {
            instruction: self.text("ruleTask", &[&file, &text]),
            scope,
            provider,
            ..TaskInput::default()
        };
        let mut batch = origin(Source::Rule, TOPIC.to_owned(), sources);
        batch.title = self.text("ruleTitle", &[]);
        self.launch(&input, batch)
    }

    /// The first editable rulebook note for the folders.
    fn rule_file(&self, scope: &[String]) -> Option<String> {
        let config = self.config();
        let folders = if scope.is_empty() {
            &config.allow
        } else {
            scope
        };
        folders
            .iter()
            .flat_map(|folder| config.rulebook_files(folder))
            .find(|file| self.0.vault.allowed(file))
            .cloned()
    }
}

/// What a rule from this batch may quote: all it read and its own notes, also those not
/// written yet: they may be later. Unknown stays unknown.
fn drawn(batch: &Batch) -> Option<Vec<String>> {
    let mut sources = batch.sources.clone()?;
    sources.extend(batch.files.iter().map(|file| file.path.clone()));
    Some(sources)
}

fn word_set(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| word.chars().count() >= MIN_WORD)
        .map(str::to_owned)
        .collect()
}

/// The share of words two texts have in common (Jaccard).
#[expect(clippy::cast_precision_loss, reason = "texts are short")]
fn overlap(a: &HashSet<String>, b: &HashSet<String>) -> f64 {
    let common = a.intersection(b).count();
    if common == 0 {
        return 0.0;
    }
    common as f64 / (a.len() + b.len() - common) as f64
}
