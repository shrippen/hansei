//! The calls of the front ends, each handed to the module that does the work.

use std::sync::mpsc::Receiver;

use hansei_batch::{Decision, Message};

use crate::{
    Api, BatchSummary, BatchView, CompareView, DecideResult, Estimate, Event, FeedbackInput,
    FileSummary, FileView, FindingsView, Freshness, HomeView, JournalView, Layout, ProviderCheck,
    Result, RuleSectionView, Secrets, Service, SettingsPatch, SettingsView, StatusView, TaskInput,
    Unsubscribe, Verdict,
};

impl Api for Service {
    fn status(&self) -> Result<StatusView> {
        Ok(self.status_view())
    }

    fn home(&self) -> Result<HomeView> {
        Ok(self.home_view())
    }

    fn findings(&self, freshness: Freshness) -> Result<FindingsView> {
        Ok(self.findings_view(freshness))
    }

    fn batches(&self) -> Result<Vec<BatchSummary>> {
        Ok(self.summaries())
    }

    fn batch(&self, id: &str) -> Result<BatchView> {
        self.batch_view(id)
    }

    fn file(&self, id: &str, path: &str, layout: Layout, secrets: Secrets) -> Result<FileView> {
        self.file_view(id, path, layout, secrets)
    }

    fn compare(
        &self,
        id: &str,
        path: &str,
        from: usize,
        to: usize,
        layout: Layout,
    ) -> Result<CompareView> {
        self.compare_versions(id, path, from, to, layout)
    }

    fn decide(
        &self,
        id: &str,
        path: &str,
        hunk: &str,
        decision: Decision,
        reason: &str,
    ) -> Result<DecideResult> {
        self.decide_hunk(id, path, hunk, decision, reason)
    }

    fn decide_file(&self, id: &str, path: &str, decision: Decision) -> Result<DecideResult> {
        self.decide_open(id, path, decision)
    }

    fn edit_hunk(&self, id: &str, path: &str, hunk: &str, text: &str) -> Result<FileSummary> {
        self.replace_hunk(id, path, hunk, text)
    }

    fn edit_file(&self, id: &str, path: &str, content: &str) -> Result<FileSummary> {
        self.replace_proposal(id, path, content)
    }

    fn set_version(&self, id: &str, path: &str, n: usize) -> Result<FileSummary> {
        self.choose_version(id, path, n)
    }

    fn reopen(&self, id: &str, path: &str) -> Result<FileSummary> {
        self.reopen_file(id, path)
    }

    fn undo_file(&self, id: &str, path: &str) -> Result<FileSummary> {
        self.undo_last(id, path)
    }

    fn undo_batch(&self, id: &str) -> Result<BatchSummary> {
        self.undo_all(id)
    }

    fn journal(&self, limit: usize) -> Result<Vec<JournalView>> {
        Ok(self.journal_views(limit))
    }

    fn journal_diff(&self, id: &str) -> Result<CompareView> {
        self.journal_rows(id)
    }

    fn discard(&self, id: &str) -> Result<()> {
        self.discard_batch(id)
    }

    fn cancel(&self, id: &str) -> Result<()> {
        self.stop(id, None);
        Ok(())
    }

    fn task(&self, input: TaskInput) -> Result<BatchSummary> {
        self.new_task(&input)
    }

    fn estimate(&self, input: &TaskInput) -> Result<Estimate> {
        self.estimate_task(input)
    }

    fn feedback(&self, input: FeedbackInput) -> Result<Message> {
        self.revise_batch(input)
    }

    fn regenerate(&self, id: &str, path: &str, hunk: &str) -> Result<Message> {
        self.ask_again(id, path, hunk)
    }

    fn suggestion(
        &self,
        id: &str,
        suggestion: &str,
        verdict: Verdict,
    ) -> Result<Option<BatchSummary>> {
        self.judge_suggestion(id, suggestion, verdict)
    }

    fn finding_batch(&self, rule: &str, provider: &str) -> Result<BatchSummary> {
        self.batch_from_finding(rule, provider)
    }

    fn import(&self) -> Result<usize> {
        self.import_queue()
    }

    fn settings(&self) -> Result<SettingsView> {
        Ok(self.settings_view())
    }

    fn set_settings(&self, patch: SettingsPatch) -> Result<SettingsView> {
        self.change_settings(patch)
    }

    fn set_key(&self, provider: &str, key: &str) -> Result<()> {
        self.store_key(provider, key)
    }

    fn check_provider(&self, name: &str) -> ProviderCheck {
        self.try_provider(name)
    }

    fn rule_section(&self, reference: &str) -> Result<RuleSectionView> {
        self.find_section(reference)
    }

    fn dismiss_update(&self, version: &str) -> Result<()> {
        self.hide_update(version)
    }

    fn subscribe(&self) -> (Receiver<Event>, Unsubscribe) {
        self.listen()
    }
}
