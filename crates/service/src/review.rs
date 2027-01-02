//! What the front ends see of the batches and their files.

use std::collections::HashMap;

use hansei_batch::{Batch, Decision, File, FileStatus, Scope};
use hansei_diff::Diff;
use hansei_redact::mask;
use hansei_vault::hash;

use crate::flow::{first_file, first_hunk, folds};
use crate::masks::{compared, mask_rows};
use crate::{
    BatchSummary, BatchView, CompareView, Error, FileState, FileSummary, FileView, HunkView,
    Layout, Reported, Result, Secrets, Service, VersionView,
};

/// A file of a batch.
pub(crate) fn file_of<'a>(batch: &'a Batch, path: &str) -> Result<&'a File> {
    batch.file(path).ok_or(Error::NoFile)
}

/// A file of a batch, to change it.
pub(crate) fn file_mut<'a>(batch: &'a mut Batch, path: &str) -> Result<&'a mut File> {
    batch.file_mut(path).ok_or(Error::NoFile)
}

impl Service {
    /// All batches, newest first.
    pub(crate) fn summaries(&self) -> Vec<BatchSummary> {
        let store = self.store();
        store.all().into_iter().map(|b| self.summary(b)).collect()
    }

    pub(crate) fn batch_view(&self, id: &str) -> Result<BatchView> {
        let store = self.store();
        let batch = store.get(id)?;
        let mut thread = batch.thread.clone();
        for message in &mut thread {
            message.text = mask(&message.text);
        }
        let summary = BatchSummary {
            found: Reported::Notes(batch.found.clone()),
            ..self.summary(batch)
        };
        Ok(BatchView {
            batch: summary,
            instruction: mask(&batch.instruction),
            summary: batch.summary.clone(),
            scope: batch.scope.clone(),
            thread,
            suggestions: batch.suggestions.clone(),
            first: first_file(batch),
        })
    }

    pub(crate) fn summary(&self, batch: &Batch) -> BatchSummary {
        BatchSummary {
            id: batch.id.clone(),
            title: batch.title.clone(),
            topic: batch.topic.clone(),
            status: batch.status,
            column: batch.column(),
            source: batch.source,
            provider: batch.provider.clone(),
            progress: batch.progress.clone(),
            error: self.batch_error(batch),
            counts: batch.counts(),
            questions: batch.open_questions(),
            found: Reported::Count(batch.found.len()),
            revising: batch.revising,
            running: self.is_running(&batch.id),
            created: batch.created,
            updated: batch.updated,
            usage: batch.usage,
            rule: batch.rule.clone(),
            files: batch.files.iter().map(|f| self.file_summary(f)).collect(),
        }
    }

    /// What the front ends show on a batch: why the AI run failed and whether the batch is
    /// only in memory.
    fn batch_error(&self, batch: &Batch) -> String {
        let parts = [batch.error.clone(), self.unsaved(batch)];
        let parts: Vec<String> = parts.into_iter().filter(|p| !p.is_empty()).collect();
        parts.join(" · ")
    }

    pub(crate) fn file_summary(&self, file: &File) -> FileSummary {
        let diff = file.diff();
        let count = |wanted| {
            let decisions = diff.hunks.iter().map(|hunk| file.decision(&hunk.id));
            decisions.filter(|decision| *decision == wanted).count()
        };
        let is_stale = file.status == FileStatus::Open && self.is_stale(file);
        FileSummary {
            path: file.path.clone(),
            status: if is_stale {
                FileState::Stale
            } else {
                file.status.into()
            },
            open: count(Decision::Pending),
            hunks: diff.hunks.len(),
            accepted: count(Decision::Accepted),
            versions: file.versions.len(),
            feedback: file.versions.len() > 1,
            new: !file.exists,
        }
    }

    /// Whether the vault note changed since the proposal was made.
    pub(crate) fn is_stale(&self, file: &File) -> bool {
        match self.0.vault.read(&file.path) {
            Err(_) => true,
            Ok(None) => file.exists,
            Ok(Some(current)) => hash(&current) != file.base_hash,
        }
    }

    pub(crate) fn file_view(
        &self,
        id: &str,
        path: &str,
        layout: Layout,
        secrets: Secrets,
    ) -> Result<FileView> {
        let store = self.store();
        let batch = store.get(id)?;
        let file = file_of(batch, path)?;
        let diff = file.diff();
        let (mut base, mut content) = (file.base.clone(), file.content().to_owned());
        let mut rows = diff.rows(layout.mode, layout.lines());
        if secrets == Secrets::Masked {
            rows = mask_rows(rows, &base, &content);
            (base, content) = (mask(&base), mask(&content));
        }

        let hunks = hunk_views(batch, file, &diff);
        Ok(FileView {
            batch: batch.id.clone(),
            path: file.path.clone(),
            status: file.status,
            stale: file.status == FileStatus::Open && self.is_stale(file),
            exists: file.exists,
            summary: file.summary.clone(),
            mode: layout.mode,
            folds: folds(&rows, &hunks),
            rows,
            hunks,
            first: first_hunk(file),
            versions: version_views(file),
            current: file.latest().map_or(0, |version| version.n),
            oldest: file.outdated + 1,
            content,
            base,
            revealed: secrets == Secrets::Revealed,
        })
    }

    pub(crate) fn compare_versions(
        &self,
        id: &str,
        path: &str,
        from: usize,
        to: usize,
        layout: Layout,
    ) -> Result<CompareView> {
        let store = self.store();
        let file = file_of(store.get(id)?, path)?;
        let text = |n: usize| match n.checked_sub(1) {
            None => Ok(file.base.as_str()),
            Some(at) => match file.versions.get(at) {
                Some(version) => Ok(version.content.as_str()),
                None => Err(no_version(n)),
            },
        };
        Ok(CompareView {
            from,
            to,
            rows: compared(text(from)?, text(to)?, layout),
        })
    }
}

pub(crate) fn no_version(n: usize) -> Error {
    Error::Text(format!("version {n} does not exist"))
}

fn hunk_views(batch: &Batch, file: &File, diff: &Diff) -> Vec<HunkView> {
    let mut feedback: HashMap<&str, usize> = HashMap::new();
    for message in &batch.thread {
        if message.scope == Scope::Hunk && message.path == file.path {
            *feedback.entry(&message.hunk).or_default() += 1;
        }
    }
    diff.hunks
        .iter()
        .map(|hunk| {
            let state = file.decision(&hunk.id);
            let explained = file.explanation(hunk);
            HunkView {
                id: hunk.id.clone(),
                index: hunk.index,
                heading: hunk.heading.clone(),
                state,
                reason: explained.map(|c| c.reason.clone()).unwrap_or_default(),
                rule: explained.map(|c| c.rule.clone()).unwrap_or_default(),
                rejected: file.reasons.get(&hunk.id).cloned().unwrap_or_default(),
                old_start: hunk.old_start + 1,
                old_count: hunk.old_lines.len(),
                new_start: hunk.new_start + 1,
                new_count: hunk.new_lines.len(),
                feedback: feedback.get(hunk.id.as_str()).copied().unwrap_or(0),
                folded: state != Decision::Pending,
            }
        })
        .collect()
}

fn version_views(file: &File) -> Vec<VersionView> {
    file.versions
        .iter()
        .map(|version| VersionView {
            n: version.n,
            author: version.author,
            note: version.note.clone(),
            created: version.created,
        })
        .collect()
}
