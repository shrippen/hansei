//! What Andon finds when it compares the notes with the compose files.

use std::collections::{BTreeMap, HashSet};
use std::thread;

use hansei_andon::{DRIFT, Finding, ORPHAN, RULES, fetch};
use hansei_config::ANDON_KEY;
use hansei_redact::mask;
use hansei_rules::{Finding as Row, Summary};
use jiff::SignedDuration;

use crate::runs::shortened;
use crate::service::locked;
use crate::{AndonView, Event, EventKind, FindingsView, Freshness, Service};

const KEEP: SignedDuration = SignedDuration::from_mins(10);
/// Characters of a text from Andon in a row.
const ROW_MAX: usize = 300;

/// What Andon answered last. A failed or incomplete answer keeps the findings known before:
/// only a complete one says that something is fixed.
#[derive(Default)]
pub struct Docs {
    findings: Vec<Finding>,
    pub view: AndonView,
    pub is_fetching: bool,
    /// Why the last state did not reach Andon.
    pub send_error: String,
}

impl Service {
    /// The findings that concern the allowed folders, None without Andon. `Fresh` asks Andon
    /// now; otherwise an old answer is renewed in the background, so no page waits for the
    /// network.
    pub(crate) fn andon_findings(&self, freshness: Freshness) -> Option<(Vec<Finding>, AndonView)> {
        if self.config().andon.url.is_empty() {
            return None;
        }
        match freshness {
            Freshness::Fresh => self.fetch_andon(),
            Freshness::Cached => self.renew_andon(),
        }
        let docs = locked(&self.0.docs);
        let concerning = docs.findings.iter().filter(|f| self.concerns(f));
        Some((concerning.cloned().collect(), docs.view.clone()))
    }

    /// Drops unknown rules and notes Hansei may not see or that are gone meanwhile.
    fn concerns(&self, finding: &Finding) -> bool {
        let vault = &self.0.vault;
        let path = finding.path.as_str();
        RULES.contains(&finding.rule.as_str())
            && (path.is_empty() || vault.allowed(path) && vault.content(path).is_some())
    }

    /// Asks Andon in the background when the last answer is old. Closing does not wait for
    /// it: the answer only changes what is in memory.
    fn renew_andon(&self) {
        let mut docs = locked(&self.0.docs);
        let now = self.timestamp();
        let is_young = docs
            .view
            .checked
            .is_some_and(|last| now.duration_since(last) < KEEP);
        if docs.is_fetching || is_young || self.is_closed() {
            return;
        }
        docs.is_fetching = true;
        let service = self.clone();
        thread::spawn(move || {
            service.fetch_andon();
            locked(&service.0.docs).is_fetching = false;
            service.publish(&Event::new(EventKind::Vault)); // the findings load again
        });
    }

    fn fetch_andon(&self) {
        let url = self.config().andon.url.clone();
        let answer = match self.0.options.keys.get(ANDON_KEY) {
            Ok(token) => fetch(&url, &token).map_err(|error| match error {
                hansei_andon::Error::Key => self.text("andonBadKey", &[]),
                other => self.text("andonDown", &[&other]),
            }),
            Err(hansei_secrets::Error::Missing) => Err(self.text("andonNoKey", &[])),
            Err(other) => Err(self.text("andonDown", &[&other])),
        };

        let mut docs = locked(&self.0.docs);
        docs.view = AndonView {
            complete: answer.as_ref().is_ok_and(|answer| answer.complete),
            error: answer.as_ref().err().cloned().unwrap_or_default(),
            checked: Some(self.timestamp()),
        };
        let Ok(mut answer) = answer else {
            return;
        };
        if !answer.complete {
            let known: HashSet<String> = answer.findings.iter().map(|f| f.id.clone()).collect();
            let earlier = docs.findings.drain(..).filter(|f| !known.contains(&f.id));
            answer.findings.extend(earlier);
        }
        docs.findings = answer.findings;
    }

    /// Puts Andon's findings beside those of the checks. They do not count for the
    /// conformity: that is the share of notes that follow the rulebook.
    pub(crate) fn add_andon(&self, to: &mut FindingsView, freshness: Freshness) {
        let Some((found, mut view)) = self.andon_findings(freshness) else {
            return;
        };
        if view.error.is_empty() {
            view.error.clone_from(&locked(&self.0.docs).send_error);
        }
        to.andon = Some(view);

        let mut sums: BTreeMap<&str, Summary> = BTreeMap::new();
        for finding in &found {
            to.report.findings.push(row(finding));
            let sum = sums.entry(&finding.rule).or_insert_with(|| Summary {
                rule: finding.rule.clone(),
                count: 0,
                paths: Vec::new(),
            });
            sum.count += 1;
            if !finding.path.is_empty() && !sum.paths.contains(&finding.path) {
                sum.paths.push(finding.path.clone());
            }
        }
        let in_order = RULES.iter().filter_map(|rule| sums.remove(rule));
        to.report.summary.extend(in_order);
    }
}

fn row(finding: &Finding) -> Row {
    let is_link = ["https://", "http://"]
        .iter()
        .any(|scheme| finding.compose.starts_with(scheme));
    Row {
        rule: finding.rule.clone(),
        path: finding.path.clone(),
        line: 0,
        excerpt: shortened(&flat(&services(finding)), ROW_MAX),
        detail: shortened(&flat(&detail(finding)), ROW_MAX),
        id: finding.id.clone(),
        link: if is_link {
            finding.compose.clone()
        } else {
            String::new()
        },
    }
}

/// Names what the finding is about, e.g. "regis/kometa".
pub(crate) fn detail(finding: &Finding) -> String {
    match finding.rule.as_str() {
        ORPHAN => finding.link.clone(),
        DRIFT => {
            let changes = finding.changes.iter();
            let list: Vec<String> = changes
                .map(|c| format!("{}: {} → {} ({})", c.field, c.old, c.new, c.from))
                .collect();
            list.join(", ")
        }
        _ => format!("{}/{}", finding.host, finding.stack),
    }
}

/// Lists the services of the stack, e.g. "kometa (kometateam/kometa:latest)".
pub(crate) fn services(finding: &Finding) -> String {
    let services = finding.services.iter();
    let list: Vec<String> = services
        .map(|service| {
            let inner = joined(&[&service.image, &service.ports.join(" ")], ", ");
            if inner.is_empty() {
                service.name.clone()
            } else {
                format!("{} ({inner})", service.name)
            }
        })
        .collect();
    list.join("; ")
}

/// The parts that are not empty.
pub(crate) fn joined(parts: &[&str], between: &str) -> String {
    let parts: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    parts.join(between)
}

/// Keeps a text from outside on one line, without secrets. A prompt gets all of it: half a
/// value is wrong.
pub(crate) fn flat(text: &str) -> String {
    let words = mask(text);
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}
