//! The checks without AI and the batches built from them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use hansei_agent::Proposal;
use hansei_batch::{Author, Batch, Change, Source, Status, new_id};
use hansei_config::Config;
use hansei_rules::{Finding, Id, ORDER, Report, check, outside_links, word_re};
use jiff::SignedDuration;

use crate::feedback::folder_of;
use crate::service::locked;
use crate::tasks::origin;
use crate::{BatchSummary, Error, Event, FindingsView, Freshness, Result, Service, TaskInput};

/// How long a report stays good.
const KEEP: SignedDuration = SignedDuration::from_secs(10);

impl Service {
    /// The findings of the checks (kept for a few seconds) and of Andon.
    pub(crate) fn findings_view(&self, freshness: Freshness) -> FindingsView {
        let report = self.check_notes(freshness);
        let mut view = FindingsView {
            report: Report::clone(&report),
            titles: self.rule_titles(),
            open: BTreeMap::new(),
            andon: None,
        };
        self.add_andon(&mut view, freshness);
        for batch in self.store().all() {
            if !batch.rule.is_empty() && !matches!(batch.status, Status::Done | Status::Failed) {
                view.open.insert(batch.rule.clone(), batch.id.clone());
            }
        }
        view
    }

    /// The findings of the own checks.
    pub(crate) fn check_notes(&self, freshness: Freshness) -> Arc<Report> {
        self.rescan(freshness);
        let mut kept = locked(&self.0.report);
        let now = self.now();
        if let Some(report) = kept.as_ref() {
            let is_old = now.timestamp().duration_since(report.checked) > KEEP;
            if freshness == Freshness::Cached && !is_old {
                return Arc::clone(report);
            }
        }
        let report = Arc::new(check(&self.0.vault, &self.config(), &now));
        *kept = Some(Arc::clone(&report));
        self.raise_history(self.0.stats.conformity(&now, report.conformity));
        self.wake_andon();
        report
    }

    fn rule_titles(&self) -> BTreeMap<String, String> {
        let own = ORDER.iter().map(|id| id.as_str());
        own.chain(hansei_andon::RULES)
            .map(|rule| (rule.to_owned(), self.rule_title(rule)))
            .collect()
    }

    pub(crate) fn rule_title(&self, rule: &str) -> String {
        self.text(&format!("rule.{rule}"), &[])
    }

    /// Builds a batch for all findings of one rule: code names with a known replacement are
    /// fixed without AI, everything else goes to the AI.
    pub(crate) fn batch_from_finding(&self, rule: &str, provider: &str) -> Result<BatchSummary> {
        if hansei_andon::RULES.contains(&rule) {
            return self.batch_from_andon(rule, provider);
        }
        let report = self.check_notes(Freshness::Fresh);
        let of_rule = report.findings.iter().filter(|f| f.rule == rule);
        let mut found: Vec<&Finding> = of_rule.collect();
        if found.is_empty() {
            return Err(Error::Text(format!("no findings for {rule}")));
        }
        if rule == Id::Codename.as_str()
            && let Some(summary) = self.codename_batch(&found)?
        {
            return Ok(summary);
        }

        let is_local = self.provider(provider)?.is_local();
        found.retain(|f| is_local || !self.0.vault.is_local_only(&f.path));
        if found.is_empty() {
            return Err(self.error("localOnlyFindings", &[]));
        }
        let mut list = String::new();
        for f in &found {
            let _ = writeln!(list, "- {}:{} {} {}", f.path, f.line, f.detail, f.excerpt);
        }
        let paths: BTreeSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
        let scope: BTreeSet<&str> = paths.iter().map(|path| folder_of(path)).collect();

        let title = self.rule_title(rule);
        let input = TaskInput {
            instruction: self.text("findingTask", &[&title, &list]),
            scope: scope.into_iter().map(str::to_owned).collect(),
            provider: provider.to_owned(),
            ..TaskInput::default()
        };
        let sources = paths.into_iter().map(str::to_owned).collect();
        let mut batch = origin(Source::Ai, title, Some(sources));
        rule.clone_into(&mut batch.rule);
        self.launch(&input, batch)
    }

    /// Replaces code names that have a configured replacement. None if no name has one.
    fn codename_batch(&self, found: &[&Finding]) -> Result<Option<BatchSummary>> {
        let config = self.config();
        let now = self.timestamp();
        let mut batch = Batch {
            id: new_id(),
            title: self.text("codenameTitle", &[]),
            status: Status::Review,
            rule: Id::Codename.as_str().to_owned(),
            summary: self.text("codenameSummary", &[]),
            created: now,
            updated: now,
            ..origin(
                Source::Rules,
                self.rule_title(Id::Codename.as_str()),
                Some(Vec::new()),
            )
        };

        let paths: BTreeSet<&str> = found.iter().map(|f| f.path.as_str()).collect();
        for path in paths {
            if batch.files.len() >= config.max_batch_files {
                break;
            }
            let Ok(Some(base)) = self.0.vault.read(path) else {
                continue;
            };
            let (content, changes) = self.replace_codenames(&config, &base);
            if content == base {
                continue;
            }
            let proposal = Proposal {
                path: path.to_owned(),
                content,
                summary: String::new(),
                changes,
                base,
                exists: true,
            };
            self.add_proposals(&mut batch, vec![proposal], Author::Rules, "");
        }
        if batch.files.is_empty() {
            return Ok(None);
        }

        let id = batch.id.clone();
        let mut store = self.store();
        store.put(batch)?;
        self.publish(&Event::batch(&id));
        Ok(Some(self.summary(store.get(&id)?)))
    }

    fn replace_codenames(&self, config: &Config, text: &str) -> (String, Vec<Change>) {
        let mut text = text.to_owned();
        let mut changes = Vec::new();
        for (old, new) in &config.checks.codenames {
            let Ok(name) = word_re(old) else {
                continue;
            };
            if new.is_empty() || !name.is_match(&text) {
                continue;
            }
            let with = format!("${{1}}{}${{2}}", new.replace('$', "$$"));
            text = outside_links(&text, |part| name.replace_all(part, &with).into_owned());
            changes.push(Change {
                before: old.clone(),
                after: new.clone(),
                reason: self.text("codenameReason", &[old, new]),
                rule: Id::Codename.as_str().to_owned(),
            });
        }
        (text, changes)
    }
}
