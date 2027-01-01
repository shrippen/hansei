//! Lets the AI work on Andon's findings.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use hansei_andon::{Finding, MISSING};
use hansei_batch::Source;
use hansei_llm::Provider;

use crate::andon::{detail, flat, joined, services};
use crate::feedback::folder_of;
use crate::tasks::origin;
use crate::{BatchSummary, Error, Freshness, Result, Service, TaskInput};

/// What a new note looks like, for the prompt.
#[derive(Default)]
struct Pattern {
    text: String,
    /// The note it quotes.
    template: Option<String>,
}

/// Andon's findings of a rule that a new batch may take.
#[derive(Default)]
struct Unclaimed {
    found: Vec<Finding>,
    /// Findings in notes this model may not see.
    withheld: usize,
    /// Why Andon did not answer.
    error: String,
}

impl Service {
    /// Lets the AI work on Andon's findings of one rule, at most as many as a batch has
    /// files. The batch claims them, so the next one takes the rest.
    pub(crate) fn batch_from_andon(&self, rule: &str, provider: &str) -> Result<BatchSummary> {
        let key = format!("andonTask.{rule}");
        let task = self.text(&key, &[]);
        if task == key {
            return Err(self.error("andonNoTask", &[]));
        }
        let model = self.provider(provider)?;
        let Unclaimed {
            found,
            withheld,
            error,
        } = self.unclaimed(rule, model.as_ref());
        if found.is_empty() {
            return Err(match (error.is_empty(), withheld) {
                (false, _) => Error::Text(error),
                (true, 0) => Error::Text(format!("no findings for {rule}")),
                (true, _) => self.error("localOnlyFindings", &[]),
            });
        }
        let pattern = self.andon_pattern(rule, model.as_ref())?;

        let mut list = String::new();
        let mut scope = BTreeSet::new();
        let mut sources: Vec<String> = pattern.template.into_iter().collect();
        for f in &found {
            let parts = [&f.path, &detail(f), &f.compose, &services(f)];
            let _ = writeln!(
                list,
                "- {}",
                flat(&joined(&parts.map(|p| p.as_str()), " | "))
            );
            if !f.path.is_empty() {
                sources.push(f.path.clone());
                scope.insert(folder_of(&f.path).to_owned());
            }
        }
        let input = TaskInput {
            instruction: format!("{task}\n{list}{}", pattern.text),
            scope: scope.into_iter().collect(),
            provider: provider.to_owned(),
            ..TaskInput::default()
        };
        let mut batch = origin(Source::Ai, self.rule_title(rule), Some(sources));
        rule.clone_into(&mut batch.rule);
        batch.claims = found.into_iter().map(|f| f.id).collect();
        self.launch(&input, batch)
    }

    /// Says what a new note looks like: the template from the settings or, without one, a
    /// note that exists. Only services without a note need it.
    fn andon_pattern(&self, rule: &str, provider: &dyn Provider) -> Result<Pattern> {
        if rule != MISSING {
            return Ok(Pattern::default());
        }
        let config = self.config();
        let template = &config.andon.template;
        if template.is_empty() {
            return Ok(Pattern {
                text: format!("\n{}", self.text("andonNoTemplate", &[])),
                template: None,
            });
        }

        let Ok(Some(text)) = self.0.vault.read(template) else {
            return Err(self.error("andonTemplateGone", &[template]));
        };
        if !provider.is_local() && self.0.vault.is_local_only(template) {
            return Err(self.error("andonTemplateLocal", &[template]));
        }
        Ok(Pattern {
            text: format!("\n{}", self.text("andonTemplate", &[template, &text])),
            template: Some(template.clone()),
        })
    }

    /// Andon's findings of a rule that no open batch works on. Notes for local models only
    /// stay out of a task for another one and are counted: the finding quotes their
    /// frontmatter. What an earlier batch had comes last, the oldest first, so each finding
    /// gets its turn.
    fn unclaimed(&self, rule: &str, provider: &dyn Provider) -> Unclaimed {
        let claims = self.store().claims();
        self.rescan(Freshness::Fresh); // the findings are checked against the notes
        let Some((findings, view)) = self.andon_findings(Freshness::Fresh) else {
            return Unclaimed::default();
        };
        let is_local = provider.is_local();
        let (withheld, mut found): (Vec<_>, Vec<_>) = findings
            .into_iter()
            .filter(|f| f.rule == rule && !claims.open.contains(&f.id))
            .partition(|f| !is_local && !f.path.is_empty() && self.0.vault.is_local_only(&f.path));
        found.sort_by_key(|f| claims.past.get(&f.id).copied());
        found.truncate(self.config().max_batch_files);
        Unclaimed {
            found,
            withheld: withheld.len(),
            error: view.error,
        }
    }
}
