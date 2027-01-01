//! AI costs of the month and their limit. Every run passes three points:
//!
//! ```text
//! start   within_limit   refuses the run once the month has reached the limit
//! turns   watch_cost     stops the run when it reaches the limit on the way
//! end     record_cost    adds the run to today
//! ```
//!
//! Prices come from the settings only. A provider without a price costs nothing here, and
//! currencies are never converted: the limit holds for each of them.

use hansei_config::Provider as Settings;
use hansei_llm::{Provider, Usage};
use hansei_stats::MonthCost;

use crate::service::locked;
use crate::{Result, Service};

const USD: &str = "USD";
const EUR: &str = "EUR";
/// Prices are per million tokens.
pub const PER_MILLION: f64 = 1_000_000.0;

/// What a running AI task cost so far.
#[derive(Clone, Default)]
pub struct LiveCost {
    currency: String,
    cost: f64,
}

/// Maps the spellings the settings allow to one code, e.g. "$" → "USD".
fn currency_code(name: &str) -> &str {
    match name {
        "" | "$" => USD,
        "€" => EUR,
        code => code,
    }
}

impl Service {
    /// The settings of a provider with its prices.
    pub(crate) fn price_of(&self, provider: &dyn Provider) -> Option<Settings> {
        self.config().provider_by_name(provider.name()).cloned()
    }

    /// The price of some tokens; 0 without a configured price.
    #[expect(clippy::cast_precision_loss, reason = "no run has that many tokens")]
    fn cost_of(&self, provider: &dyn Provider, usage: Usage) -> LiveCost {
        let Some(price) = self.price_of(provider) else {
            return LiveCost::default();
        };
        let (input, output) = (usage.input as f64, usage.output as f64);
        LiveCost {
            currency: currency_code(&price.currency).to_owned(),
            cost: (input * price.price_in + output * price.price_out) / PER_MILLION,
        }
    }

    /// The month's sum in a currency, finished runs and running ones.
    fn spent(&self, currency: &str) -> f64 {
        let months = self.0.stats.month(&self.now());
        let finished = months.iter().find(|month| month.currency == currency);
        let running: f64 = locked(&self.0.runs)
            .live
            .values()
            .filter(|live| live.currency == currency)
            .map(|live| live.cost)
            .sum();
        finished.map_or(0.0, |month| month.sum) + running
    }

    /// An error if the month of a currency is used up.
    fn check_limit(&self, currency: &str) -> Result<()> {
        let limit = self.config().month_limit;
        if limit <= 0.0 {
            return Ok(());
        }
        let sum = self.spent(currency);
        if sum < limit {
            return Ok(());
        }
        let (sum, limit) = (format!("{sum:.2}"), format!("{limit:.2}"));
        Err(self.error("monthLimit", &[&sum, &limit, &currency]))
    }

    /// Refuses a run of a provider that costs money once the limit is reached.
    pub(crate) fn within_limit(&self, provider: &dyn Provider) -> Result<()> {
        match self.price_of(provider) {
            Some(price) if price.price_in > 0.0 || price.price_out > 0.0 => {
                self.check_limit(currency_code(&price.currency))
            }
            _ => Ok(()),
        }
    }

    /// Notes what a running task used so far, stops it at the limit and returns its cost.
    pub(crate) fn watch_cost(&self, id: &str, provider: &dyn Provider, usage: Usage) -> f64 {
        let live = self.cost_of(provider, usage);
        if live.cost <= 0.0 {
            return 0.0;
        }
        locked(&self.0.runs)
            .live
            .insert(id.to_owned(), live.clone());
        if let Err(error) = self.check_limit(&live.currency) {
            self.stop(id, Some(error.to_string()));
        }
        live.cost
    }

    /// Adds a finished run to today and returns its cost.
    pub(crate) fn record_cost(&self, id: &str, provider: &dyn Provider, usage: Usage) -> f64 {
        let run = self.cost_of(provider, usage);
        // From here on the run counts as finished, not twice.
        locked(&self.0.runs).live.remove(id);
        if run.cost > 0.0 {
            self.raise_history(self.0.stats.spent(&self.now(), &run.currency, run.cost));
        }
        run.cost
    }

    /// What the start page shows, with the limit: with one there is always an entry, also
    /// before the first run of the month.
    pub(crate) fn month_costs(&self) -> (Vec<MonthCost>, f64) {
        let (now, config) = (self.now(), self.config());
        let limit = config.month_limit;
        let costs = self.0.stats.month(&now);
        if !costs.is_empty() || limit <= 0.0 {
            return (costs, limit);
        }
        let currency = config
            .provider_by_name(&config.provider)
            .map_or("", |provider| &provider.currency);
        let empty = MonthCost {
            currency: currency_code(currency).to_owned(),
            sum: 0.0,
            days: vec![0.0; usize::from(now.day().unsigned_abs())],
        };
        (vec![empty], limit)
    }
}
