//! A small daily history: changes reviewed and the conformity share, for the start page
//! (streak, "heute 23 Hunks", the sparkline).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{fs, io};

use jiff::civil::Date;
use jiff::{ToSpan, Zoned};
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

const FILE_NAME: &str = "stats.yaml";
const SPARK_DAYS: usize = 8;
const WEEK_DAYS: usize = 7;
const KEEP_MONTHS: i64 = 13;

/// Reading or writing the history failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Yaml(#[from] serde_norway::Error),
}

/// One day of history.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Day {
    pub reviewed: u32,
    pub conformity: f64,
    pub has_conf: bool,

    /// AI costs of the day per currency, e.g. "EUR": 0.42. Currencies are never added up.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub costs: BTreeMap<String, f64>,
}

/// What the AI cost this month in one currency.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MonthCost {
    pub currency: String,
    pub sum: f64,
    /// From the first of the month to today.
    pub days: Vec<f64>,
}

/// What the start page shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub conformity: f64,
    pub week_ago: f64,
    pub has_week_ago: bool,
    pub reviewed_today: u32,
    pub streak: u32,
    pub spark: Vec<f64>,
    pub spark_days: Vec<String>,
    /// Changes reviewed per day, the last seven days, oldest first.
    pub week: Vec<u32>,
}

// The content of the file; days are keyed "2027-01-31", so they sort by date.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct History {
    days: BTreeMap<String, Day>,
}

/// The history file.
pub struct Stats {
    dir: PathBuf,
    history: Mutex<History>,
}

impl Stats {
    /// Loads the history from `data_dir`.
    pub fn open(data_dir: &Path) -> Result<Self, Error> {
        let history = match fs::read_to_string(data_dir.join(FILE_NAME)) {
            Ok(raw) => serde_norway::from_str(&raw)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => History::default(),
            Err(e) => return Err(e.into()),
        };

        Ok(Self {
            dir: data_dir.to_path_buf(),
            history: Mutex::new(history),
        })
    }

    /// Counts decided changes for today.
    pub fn reviewed(&self, now: &Zoned, n: u32) -> Result<(), Error> {
        let mut history = self.lock();
        history.day(now).reviewed += n;
        self.save(&mut history)
    }

    /// Stores today's share of clean notes.
    pub fn conformity(&self, now: &Zoned, share: f64) -> Result<(), Error> {
        let mut history = self.lock();
        let day = history.day(now);
        if day.has_conf && day.conformity == share {
            return Ok(());
        }

        day.conformity = share;
        day.has_conf = true;
        self.save(&mut history)
    }

    /// Adds the cost of an AI run to today.
    pub fn spent(&self, now: &Zoned, currency: &str, cost: f64) -> Result<(), Error> {
        let mut history = self.lock();
        *history
            .day(now)
            .costs
            .entry(currency.to_owned())
            .or_default() += cost;
        self.save(&mut history)
    }

    /// Sums the AI costs of the current month, one entry per currency.
    pub fn month(&self, now: &Zoned) -> Vec<MonthCost> {
        let history = self.lock();
        let today = now.date();
        let length = usize::from(today.day().unsigned_abs());

        let mut sums: BTreeMap<&str, MonthCost> = BTreeMap::new();
        for (i, date) in days_back(today).take(length).enumerate() {
            let Some(day) = history.on(date) else {
                continue;
            };
            for (currency, cost) in &day.costs {
                let month = sums.entry(currency).or_insert_with(|| MonthCost {
                    currency: currency.clone(),
                    sum: 0.0,
                    days: vec![0.0; length],
                });
                month.sum += cost;
                month.days[length - 1 - i] = *cost;
            }
        }
        sums.into_values().collect()
    }

    /// Computes streak, today's count, the value a week ago and the sparkline.
    pub fn summary(&self, now: &Zoned, current: f64) -> Summary {
        let history = self.lock();
        let today = now.date();
        let reviewed_today = history.reviewed_on(today);

        let mut summary = Summary {
            conformity: current,
            reviewed_today,
            streak: history.streak(today),
            week: history.week(today),
            ..Summary::default()
        };

        if let Some(share) = history.week_ago(today) {
            summary.week_ago = share;
            summary.has_week_ago = true;
        }

        (summary.spark_days, summary.spark) = history.spark();
        summary
    }

    /// Sets history directly (demo and tests).
    pub fn seed(&self, days: BTreeMap<String, Day>) -> Result<(), Error> {
        let mut history = self.lock();
        history.days.extend(days);
        self.save(&mut history)
    }

    fn lock(&self) -> MutexGuard<'_, History> {
        self.history.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // Writes the file and drops days older than about a year.
    fn save(&self, history: &mut History) -> Result<(), Error> {
        history.prune(Zoned::now().date());
        let raw = serde_norway::to_string(history)?;

        hansei_files::create_dir(&self.dir, hansei_files::PRIVATE_DIR)?;
        let path = self.dir.join(FILE_NAME);
        hansei_files::write(&path, raw.as_bytes(), hansei_files::PRIVATE_FILE)?;
        Ok(())
    }
}

impl History {
    fn day(&mut self, now: &Zoned) -> &mut Day {
        self.days.entry(now.date().to_string()).or_default()
    }

    fn on(&self, date: Date) -> Option<&Day> {
        self.days.get(&date.to_string())
    }

    fn reviewed_on(&self, date: Date) -> u32 {
        self.on(date).map_or(0, |day| day.reviewed)
    }

    // Consecutive days with reviews, ending today (or yesterday if today has none yet).
    fn streak(&self, today: Date) -> u32 {
        let skip = usize::from(self.reviewed_on(today) == 0);
        days_back(today)
            .skip(skip)
            .map_while(|date| (self.reviewed_on(date) > 0).then_some(1))
            .sum()
    }

    // Reviewed changes of the last seven days, for the streak tile.
    fn week(&self, today: Date) -> Vec<u32> {
        let mut week: Vec<u32> = days_back(today)
            .take(WEEK_DAYS)
            .map(|date| self.reviewed_on(date))
            .collect();
        week.reverse();
        week
    }

    // The latest recorded conformity at or before a week ago.
    fn week_ago(&self, today: Date) -> Option<f64> {
        let limit = days_back(today).nth(WEEK_DAYS)?.to_string();
        self.days
            .range(..=limit)
            .rev()
            .find(|(_, day)| day.has_conf)
            .map(|(_, day)| day.conformity)
    }

    // The last recorded conformity values with their days, oldest first.
    fn spark(&self) -> (Vec<String>, Vec<f64>) {
        let mut latest: Vec<(String, f64)> = self
            .days
            .iter()
            .rev()
            .filter(|(_, day)| day.has_conf)
            .take(SPARK_DAYS)
            .map(|(key, day)| (key.clone(), day.conformity))
            .collect();
        latest.reverse();
        latest.into_iter().unzip()
    }

    fn prune(&mut self, today: Date) {
        let cut = today.saturating_sub(KEEP_MONTHS.months()).to_string();
        self.days.retain(|key, _| *key >= cut);
    }
}

// The date itself, then each day before it.
fn days_back(from: Date) -> impl Iterator<Item = Date> {
    std::iter::successors(Some(from), |date| date.yesterday().ok())
}
