//! The state of one agent run and its way from the prompt to the outcome.

use std::collections::{BTreeMap, HashMap};

use hansei_batch::Batch;
use hansei_config::within;
use hansei_llm::Request;
use hansei_redact::Redactor;
use hansei_rules::rulebook;

use crate::{Env, Error, Outcome, Proposal, prompts, reader_of};

/// What a run is for.
#[derive(Clone, Copy)]
pub enum Goal<'a> {
    Propose,
    /// Report notes instead of proposing edits.
    Find,
    Revise(&'a Batch),
}

/// A note as the model read it: the base of its proposal.
pub struct Base {
    pub content: String,
    pub exists: bool,
}

/// The tools are called one after another.
pub struct Run<'a> {
    pub env: &'a Env<'a>,
    pub scope: &'a [String],
    pub goal: Goal<'a>,
    pub redactor: Redactor,
    pub read: HashMap<String, Base>,
    /// The latest proposal of each note, with its place in the order they came.
    pub proposals: BTreeMap<String, (usize, Proposal)>,
    pub out: Outcome,
}

impl<'a> Run<'a> {
    pub fn new(env: &'a Env<'a>, scope: &'a [String], goal: Goal<'a>) -> Self {
        Self {
            env,
            scope,
            goal,
            redactor: Redactor::new(),
            read: HashMap::new(),
            proposals: BTreeMap::new(),
            out: Outcome::default(),
        }
    }

    pub fn batch(&self) -> Option<&'a Batch> {
        match self.goal {
            Goal::Revise(batch) => Some(batch),
            Goal::Propose | Goal::Find => None,
        }
    }

    pub fn remember(&mut self, path: &str, content: &str, exists: bool) {
        let base = Base {
            content: content.to_owned(),
            exists,
        };
        self.read.insert(path.to_owned(), base);
    }

    /// Whether a note lies in the run's folders (all allowed folders if none).
    pub fn in_scope(&self, path: &str) -> bool {
        if !self.env.vault.allowed(path) {
            return false;
        }
        self.scope.is_empty()
            || self.scope.iter().any(|folder| within(path, folder))
            || self.batch().is_some_and(|b| b.file(path).is_some())
    }

    /// Whether the note must not reach this (non-local) provider.
    pub fn is_external(&self, path: &str) -> bool {
        self.env.vault.is_local_only(path) && !self.env.provider.is_local()
    }

    /// Whether a note of the batch must not reach this provider (any more): its folder was
    /// blocked or set to local models only since.
    pub fn is_withheld(&self, path: &str) -> bool {
        !self.env.vault.allowed(path) || self.is_external(path)
    }

    /// Notes that the model got text of this note, so later rounds know what it may quote.
    pub fn add_source(&mut self, path: &str) {
        if !self.out.sources.iter().any(|known| known == path) {
            self.out.sources.push(path.to_owned());
        }
    }

    /// Runs the model with the tools and collects the outcome.
    pub fn finish(mut self, prompt: &str) -> Outcome {
        let env = self.env;
        let book = rulebook(env.vault, env.config, self.scope, reader_of(env.provider));
        for file in &book.files {
            self.add_source(file);
        }
        let system = format!("{}\n\n{}", prompts::SYSTEM, book.text);

        let mut usage = hansei_llm::Usage::default();
        let request = Request {
            system: &system,
            prompt,
            tools: &mut self,
            max_turns: env.config.max_turns,
            on_event: env.on_event,
        };
        let result = env.provider.run(env.cancel, request, &mut usage);
        self.out.usage = usage;
        let text = match result {
            Ok(text) => text,
            Err(error) => {
                self.out.error = Some(error.into());
                return self.out;
            }
        };

        if self.out.reply.is_empty() {
            text.trim().clone_into(&mut self.out.reply);
        }
        let mut proposals: Vec<_> = self.proposals.into_values().collect();
        proposals.sort_by_key(|(order, _)| *order);
        self.out.proposals = proposals.into_iter().map(|(_, p)| p).collect();

        let is_empty = self.out.proposals.is_empty()
            && self.out.questions.is_empty()
            && self.out.found.is_empty();
        if is_empty && !matches!(self.goal, Goal::Revise(_)) {
            self.out.error = Some(Error::Nothing);
        }
        self.out
    }
}
