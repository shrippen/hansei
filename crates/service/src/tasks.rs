//! Starts AI tasks and turns what they propose into batches.

use hansei_agent::{Outcome, Proposal, create, find, reader_of};
use hansei_batch::{
    Author, Batch, File, FileStatus, Found, Message, Source, Status, Version, new_id,
};
use hansei_config::{Config, clean_folder, within};
use hansei_diff::compare;
use hansei_llm::{Provider, Usage};
use hansei_rules::rulebook;

use crate::costs::PER_MILLION;
use crate::{BatchSummary, Error, Estimate, Event, Result, Service, TaskInput};

const CHARS_PER_TOKEN: usize = 4;
/// Tokens of the system prompt and the tool definitions.
const PROMPT_OVERHEAD: usize = 2500;
const TITLE_MAX: usize = 48;

impl Service {
    /// Starts an AI run that builds a new batch. It returns at once; progress arrives as
    /// events.
    pub(crate) fn new_task(&self, input: &TaskInput) -> Result<BatchSummary> {
        let origin = Batch {
            sources: Some(Vec::new()),
            ..Batch::default()
        };
        self.launch(input, origin)
    }

    /// Starts a task for a batch with a known origin: `batch` brings the source and, if
    /// known, title, topic and rule. They are part of the first save.
    pub(crate) fn launch(&self, input: &TaskInput, mut batch: Batch) -> Result<BatchSummary> {
        self.refuse_if_closed()?;
        let instruction = input.instruction.trim().to_owned();
        if instruction.is_empty() {
            return Err(Error::text("empty task"));
        }
        let scope = clean_scope(&self.config(), &input.scope)?;
        let provider = self.provider(&input.provider)?;
        self.within_limit(provider.as_ref())?;

        let id = new_id();
        let now = self.timestamp();
        batch.id.clone_from(&id);
        batch.instruction.clone_from(&instruction);
        batch.scope.clone_from(&scope);
        provider.name().clone_into(&mut batch.provider);
        batch.status = Status::Working;
        (batch.created, batch.updated) = (now, now);
        if batch.title.is_empty() {
            batch.title = short_title(&instruction);
        }
        let summary = {
            let mut store = self.store();
            store.put(batch)?;
            self.summary(store.get(&id)?)
        };
        self.publish(&Event::batch(&id));

        let work = if input.find_only { find } else { create };
        let run = id.clone();
        self.start(&id, move |service, cancel| {
            let provider = provider.as_ref();
            let outcome = service.run_agent(&run, provider, cancel, |env| {
                work(env, &instruction, &scope)
            });
            service.finish_create(&run, provider, outcome);
        })?;
        Ok(summary)
    }

    /// Stores the outcome of a task.
    fn finish_create(&self, id: &str, provider: &dyn Provider, outcome: Outcome) {
        let error = self.run_error(id, &outcome);
        let cost = self.record_cost(id, provider, outcome.usage); // also for a deleted batch
        let mut store = self.store();
        let Ok(batch) = store.get_mut(id) else {
            return;
        };
        add_usage(batch, outcome.usage, cost);
        add_sources(batch, outcome.sources.iter().map(String::as_str));
        batch.progress.clear();
        batch.updated = self.timestamp();
        if !outcome.title.is_empty() {
            batch.title = outcome.title;
        }
        (batch.topic, batch.summary) = (outcome.topic, outcome.summary);
        self.add_proposals(batch, outcome.proposals, Author::Ai, "");
        batch
            .found
            .extend(outcome.found.into_iter().map(|note| Found {
                path: note.path,
                reason: note.reason,
            }));
        let has_questions = !outcome.questions.is_empty();
        add_questions(batch, outcome.questions);

        batch.status = Status::Review;
        if let Some(error) = error {
            batch.error = self.text("failed", &[&error]);
            if batch.files.is_empty() {
                batch.status = Status::Failed;
            }
        } else if batch.files.is_empty() && !has_questions && batch.found.is_empty() {
            batch.status = Status::Failed;
            batch.error = self.text("noProposal", &[]);
        }
        self.raise(self.save(&mut store, id));
        self.publish(&Event::batch(id));
    }

    /// Turns proposals into files and versions of the batch. A proposal without line changes
    /// (e.g. only the final newline differs) adds nothing; if a revision drops every change
    /// of a file, the file is skipped, so it never blocks the batch. A written note opens
    /// again for what comes on top of it, e.g. your answer to a question; a rejected one
    /// stays rejected. If you changed an open note since, the proposal stands on your text.
    pub(crate) fn add_proposals(
        &self,
        batch: &mut Batch,
        proposals: Vec<Proposal>,
        author: Author,
        note: &str,
    ) {
        for proposal in proposals {
            let Proposal { path, base, .. } = &proposal;
            let is_changed = !compare(base, &proposal.content).hunks.is_empty();
            if !is_changed {
                let dropped = batch.file(path).filter(|f| f.status == FileStatus::Open);
                if let Some(status) = dropped.map(|file| self.settled(file))
                    && let Some(file) = batch.file_mut(path)
                {
                    file.status = status;
                }
                continue;
            }
            if proposal.exists {
                add_sources(batch, [path.as_str()]);
            }
            if batch.file(path).is_none() {
                batch.files.push(File::new(path, base, proposal.exists));
            }
            let Some(file) = batch.file_mut(path) else {
                continue;
            };
            if file.status == FileStatus::Applied {
                file.move_base(base, proposal.exists);
                file.status = FileStatus::Open;
                file.decisions.clear();
                file.reasons.clear();
            }
            let is_moved = file.base != *base || file.exists != proposal.exists;
            if is_moved && file.status == FileStatus::Open && self.is_stale(file) {
                // Not if the base is what the vault holds: an undo during the run put it there.
                file.move_base(base, proposal.exists);
            }
            if file.status != FileStatus::Open {
                continue;
            }
            file.summary = proposal.summary;
            file.add_version(Version {
                content: proposal.content,
                author,
                note: note.to_owned(),
                changes: proposal.changes,
                created: self.timestamp(),
                ..Version::default()
            });
        }
    }

    /// Predicts the size of a task: the rulebook, the prompt and at most the notes in scope.
    #[expect(clippy::cast_precision_loss, reason = "no vault has that many tokens")]
    pub(crate) fn estimate_task(&self, input: &TaskInput) -> Result<Estimate> {
        let config = self.config();
        let scope = clean_scope(&config, &input.scope)?;
        let provider = self.provider(&input.provider)?;
        let is_local = provider.is_local();
        let reader = reader_of(provider.as_ref());
        let book = rulebook(&self.0.vault, &config, &scope, reader);

        let mut chars =
            PROMPT_OVERHEAD * CHARS_PER_TOKEN + book.text.len() + input.instruction.len();
        let mut estimate = Estimate {
            local: is_local,
            ..Estimate::default()
        };
        let folders = if scope.is_empty() {
            &config.allow
        } else {
            &scope
        };
        for note in self.0.vault.notes() {
            if !folders.iter().any(|folder| within(&note.path, folder)) {
                continue;
            }
            if !is_local && self.0.vault.is_local_only(&note.path) {
                estimate.blocked.push(note.path.clone());
                continue;
            }
            estimate.notes += 1;
            chars += note.size;
        }
        estimate.tokens = chars / CHARS_PER_TOKEN;
        if let Some(price) = self
            .price_of(provider.as_ref())
            .filter(|price| price.price_in > 0.0)
        {
            estimate.has_price = true;
            estimate.cost = estimate.tokens as f64 * price.price_in / PER_MILLION;
            estimate.currency = price.currency;
        }
        Ok(estimate)
    }
}

/// Keeps allowed folders only; an empty scope means all allowed folders.
fn clean_scope(config: &Config, scope: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for folder in scope {
        let folder = clean_folder(&format!("/{}", folder.trim()));
        if folder.is_empty() {
            continue;
        }
        let in_any = |list: &[String]| list.iter().any(|outer| within(&folder, outer));
        if !in_any(&config.allow) || in_any(&config.block) {
            return Err(Error::Text(format!("{folder} is not an allowed folder")));
        }
        out.push(folder);
    }
    Ok(out)
}

/// Keeps whose text the batch holds or the AI got. Unknown sources stay unknown.
pub(crate) fn add_sources<'a>(batch: &mut Batch, paths: impl IntoIterator<Item = &'a str>) {
    let Some(sources) = &mut batch.sources else {
        return;
    };
    sources.extend(paths.into_iter().map(str::to_owned));
    sources.sort();
    sources.dedup();
}

pub(crate) fn add_usage(batch: &mut Batch, usage: Usage, cost: f64) {
    batch.usage.input += usage.input;
    batch.usage.output += usage.output;
    batch.usage.cost += cost;
}

pub(crate) fn add_questions(batch: &mut Batch, questions: Vec<String>) {
    for text in questions {
        batch.add_message(Message {
            role: Author::Ai,
            text,
            question: true,
            ..Message::default()
        });
    }
}

/// Cuts a task to a provisional title until the AI names the batch.
fn short_title(instruction: &str) -> String {
    let line = instruction.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(TITLE_MAX) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line.to_owned(),
    }
}

/// The batch of a task built from a finding or a rule.
pub(crate) fn origin(source: Source, topic: String, sources: Option<Vec<String>>) -> Batch {
    Batch {
        source,
        topic,
        sources,
        ..Batch::default()
    }
}
