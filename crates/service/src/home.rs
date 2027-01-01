//! The header of every screen and the start page.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use hansei_batch::Column;
use hansei_vault::Note;

use crate::reasons::reason_views;
use crate::service::locked;
use crate::{Freshness, HomeView, Service, StatusView};

const RESCAN_AFTER: Duration = Duration::from_secs(30);
/// Levels of folders offered as scope, e.g. IT, IT/Dienste, IT/Dienste/Regis.
const SCOPE_DEPTH: usize = 3;

impl Service {
    /// Refreshes the vault index when it is old or must be fresh.
    pub(crate) fn rescan(&self, freshness: Freshness) {
        let is_young = self
            .0
            .vault
            .scanned()
            .is_some_and(|last| last.elapsed() < RESCAN_AFTER);
        if freshness == Freshness::Cached && is_young {
            return;
        }
        self.0.vault.scan();
        self.forget_report();
    }

    pub(crate) fn forget_report(&self) {
        *locked(&self.0.report) = None;
    }

    pub(crate) fn status_view(&self) -> StatusView {
        self.rescan(Freshness::Cached);
        let config = self.config();
        let notes = self.0.vault.notes();
        let age = self.0.vault.scanned().map(|last| last.elapsed());
        let now = self.timestamp();
        StatusView {
            version: self.0.options.version.clone(),
            vault: config.vault.clone(),
            vault_name: Path::new(&config.vault)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            allowed: config.allow.clone(),
            blocked: config.block.clone(),
            scopes: scopes(&config.allow, notes.iter().map(AsRef::as_ref)),
            notes: notes.len(),
            scanned: now.checked_sub(age.unwrap_or_default()).unwrap_or(now),
            provider: config.provider.clone(),
            providers: self.provider_views(),
            style: config.style,
            lang: self.0.lang.to_owned(),
            demo: self.0.options.demo,
            running: locked(&self.0.runs).count(),
            reasons: reason_views(self.0.lang),
        }
    }

    pub(crate) fn home_view(&self) -> HomeView {
        let found = self.findings_view(Freshness::Cached);
        let (costs, month_limit) = self.month_costs();
        let report = found.report;
        let mut home = HomeView {
            stats: self.0.stats.summary(&self.now(), report.conformity),
            waiting: 0,
            waiting_hunks: 0,
            next: None,
            findings: report.summary,
            titles: found.titles,
            notes: report.notes,
            open: found.open,
            checked: report.checked,
            costs,
            month_limit,
            andon: found.andon,
            update: self.new_release(),
        };

        let store = self.store();
        for batch in store.all() {
            let column = batch.column();
            if !matches!(column, Column::Review | Column::Feedback) {
                continue;
            }
            home.waiting += 1;
            let counts = batch.counts();
            home.waiting_hunks += counts.hunks - counts.accepted - counts.rejected;
            if home.next.is_none() && column == Column::Review {
                home.next = Some(self.summary(batch));
            }
        }
        home
    }
}

/// The allowed folders and the folders of allowed notes, down to some levels.
fn scopes<'a>(allow: &[String], notes: impl Iterator<Item = &'a Note>) -> Vec<String> {
    let mut out: BTreeSet<&str> = allow.iter().map(String::as_str).collect();
    for note in notes {
        let ends = note.path.match_indices('/').map(|(at, _)| at);
        out.extend(ends.take(SCOPE_DEPTH).map(|end| &note.path[..end]));
    }
    out.into_iter().map(str::to_owned).collect()
}
