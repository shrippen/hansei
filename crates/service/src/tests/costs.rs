use std::collections::BTreeMap;

use hansei_batch::{Status, Suggestion, SuggestionStatus};
use hansei_llm::{Event as LlmEvent, Request, Usage};
use hansei_stats::Day;
use jiff::ToSpan;

use super::*;
use crate::costs::PER_MILLION;
use crate::{HomeView, Verdict};

const USD: &str = "USD";
const EUR: &str = "EUR";
/// The day of the month the tests run on.
const TODAY: i8 = 22;

/// The script model with a meter: every run uses one million input tokens, in two turns, and
/// does its work in between.
struct Paid(Script);

impl Provider for Paid {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn model(&self) -> &str {
        self.0.model()
    }

    fn is_local(&self) -> bool {
        self.0.is_local()
    }

    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn run(
        &self,
        cancel: &Cancel,
        request: Request,
        usage: &mut Usage,
    ) -> Result<String, LlmError> {
        let full = Usage {
            input: PER_MILLION as u64,
            ..Usage::default()
        };
        let half = Usage {
            input: full.input / 2,
            ..Usage::default()
        };
        let on_event = request.on_event;
        *usage = half;
        on_event(LlmEvent::Usage(half));
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let result = self.0.run(cancel, request, &mut Usage::default());
        on_event(LlmEvent::Usage(full));
        *usage = full;
        result
    }
}

/// Noon of a day in the current month. Fixed dates would fall out of the history one day.
fn now() -> Zoned {
    let today = Zoned::now().date();
    let day = jiff::civil::date(today.year(), today.month(), TODAY);
    day.at(12, 0, 0, 0)
        .to_zoned(jiff::tz::TimeZone::system())
        .unwrap()
}

/// A service whose provider "script" costs 2 € per run.
fn open_paid(limit: f64) -> Fixture {
    let mut vault = hansei_testvault::new();
    vault.config.providers = vec![
        Settings {
            price_in: 2.0,
            currency: EUR.into(),
            ..script_settings(SCRIPT)
        },
        script_settings("frei"),
    ];
    SCRIPT.clone_into(&mut vault.config.provider);
    vault.config.month_limit = limit;
    let brain = Brain::new(script_model);
    let model = Arc::clone(&brain);
    let now = now();
    start(vault, brain, |o| {
        o.now = Box::new(move || now.clone());
        o.providers = Box::new(move |settings, _| {
            let provider: Arc<dyn Provider> = Arc::new(Paid(model.script(&settings.name)));
            Ok(provider)
        });
    })
}

fn home(s: &Service) -> HomeView {
    s.home().unwrap()
}

/// Puts costs into the history.
fn seed(s: &Service, days: &[(String, &[(&str, f64)])]) {
    let days = days.iter().map(|(date, costs)| {
        let costs = costs.iter().map(|&(c, sum)| (c.to_owned(), sum));
        let day = Day {
            costs: costs.collect(),
            ..Day::default()
        };
        (date.clone(), day)
    });
    s.0.stats.seed(days.collect::<BTreeMap<_, _>>()).unwrap();
}

/// A day of the current month.
fn this_month(day: i8) -> String {
    let today = now().date();
    jiff::civil::date(today.year(), today.month(), day).to_string()
}

fn spend(s: &Service, sum: f64) {
    s.0.stats.spent(&s.now(), EUR, sum).unwrap();
}

#[test]
#[expect(clippy::float_cmp, reason = "sums of small whole numbers")]
fn month_costs() {
    let s = open_paid(0.0);
    let h = home(&s);
    assert!(
        h.costs.is_empty(),
        "costs before the first run: {:?}",
        h.costs
    );
    // Last month and another currency stay apart.
    let first = now().date().first_of_month();
    let last_month = first.checked_sub(1.day()).unwrap().to_string();
    seed(
        &s,
        &[
            (last_month, &[(EUR, 50.0)]),
            (this_month(1), &[(EUR, 1.0), (USD, 7.0)]),
        ],
    );
    let sum = task(&s, "Secrets raus");
    assert_eq!(wait(&s, &sum.id).batch.usage.cost, 2.0);

    let h = home(&s);
    assert_eq!(h.costs.len(), 2, "{:?}", h.costs);
    assert!(
        h.costs[0].currency == EUR && h.costs[0].sum == 3.0 && h.costs[1].sum == 7.0,
        "{:?}",
        h.costs
    );
    let days = &h.costs[0].days;
    assert!(
        days.len() == 22 && days[0] == 1.0 && days[21] == 2.0,
        "{days:?}"
    );
    assert!(
        locked(&s.0.runs).live.is_empty(),
        "finished run still counts as running"
    );
}

/// The month has reached the limit: no run starts, no batch appears. A provider without a
/// price still works.
#[test]
fn month_limit_refuses_run() {
    let s = open_paid(4.0);
    seed(&s, &[(this_month(1), &[(EUR, 4.0)])]);
    let mut input = TaskInput {
        instruction: "Secrets raus".into(),
        ..TaskInput::default()
    };
    let err = s.task(input.clone()).expect_err("no error").to_string();
    assert!(err.contains("4.00 von 4.00 EUR"), "error {err}");
    assert_eq!(s.store().all().len(), 0, "batches after a refused run");

    input.provider = "frei".into();
    let sum = s.task(input).unwrap();
    let b = wait(&s, &sum.id);
    assert_eq!(b.batch.status, Status::Review, "{}", b.batch.error);
}

/// Feedback over the limit is kept, with the reason; only the run is refused.
#[test]
#[expect(clippy::float_cmp, reason = "sums of small whole numbers")]
fn month_limit_refuses_feedback() {
    let s = open_paid(2.5);
    let sum = task(&s, "Secrets raus");
    wait(&s, &sum.id);
    spend(&s, 1.0);
    assert!(s.feedback(comment(&sum.id, "Borg")).is_err(), "no error");
    let b = wait(&s, &sum.id);
    assert!(
        !b.batch.revising && b.batch.usage.cost == 2.0,
        "revising {}, cost {}",
        b.batch.revising,
        b.batch.usage.cost
    );
    let n = b.thread.len();
    assert!(
        n >= 2 && b.thread[n - 2].text == "Borg" && b.thread[n - 1].text.contains("Monatsgrenze"),
        "thread {:?}",
        b.thread
    );
}

/// A run that reaches the limit on the way stops there, and what it used counts.
#[test]
#[expect(clippy::float_cmp, reason = "sums of small whole numbers")]
fn month_limit_stops_run() {
    let s = open_paid(1.0);
    let sum = task(&s, "Secrets raus");
    let b = wait(&s, &sum.id);
    assert!(
        b.batch.status == Status::Failed && b.batch.error.contains("Monatsgrenze"),
        "{:?} {:?}",
        b.batch.status,
        b.batch.error
    );
    let h = home(&s);
    assert!(
        h.costs[0].sum == 1.0 && h.month_limit == 1.0,
        "{:?}",
        h.costs
    );
}

/// A rule whose run is refused is still offered.
#[test]
fn month_limit_keeps_suggestion() {
    let s = open_paid(2.5);
    let sum = task(&s, "Secrets raus");
    wait(&s, &sum.id);
    s.store().get_mut(&sum.id).unwrap().suggestions = vec![Suggestion {
        id: "s1".into(),
        text: "Borg statt Restic".into(),
        status: SuggestionStatus::Open,
        ..Suggestion::default()
    }];
    spend(&s, 1.0);
    let result = s.suggestion(&sum.id, "s1", Verdict::Accept);
    let err = result.expect_err("no error").to_string();
    assert!(err.contains("Monatsgrenze"), "error {err}");
    let v = s.batch(&sum.id).unwrap();
    assert_eq!(v.suggestions[0].status, SuggestionStatus::Open);
}
