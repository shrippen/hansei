use std::os::unix::fs::PermissionsExt;

use super::*;

// Noon on the 20th of the running month: recent enough not to be pruned.
fn now() -> Zoned {
    Zoned::now().with().day(20).hour(12).build().unwrap()
}

fn ago(days: i64) -> Zoned {
    now().checked_sub(days.days()).unwrap()
}

fn open(dir: &Path) -> Stats {
    Stats::open(dir).unwrap()
}

#[test]
fn streak_and_week() {
    let dir = tempfile::tempdir().unwrap();
    let stats = open(dir.path());
    for (back, n) in [(1, 2), (2, 3), (4, 5), (7, 9)] {
        stats.reviewed(&ago(back), n).unwrap();
    }

    // Today has nothing yet: the streak ends yesterday.
    let summary = stats.summary(&now(), 0.5);
    assert_eq!((summary.streak, summary.reviewed_today), (2, 0));
    assert_eq!(summary.week, [0, 0, 5, 0, 3, 2, 0]);

    stats.reviewed(&now(), 1).unwrap();
    stats.reviewed(&now(), 1).unwrap();
    let summary = stats.summary(&now(), 0.5);
    assert_eq!((summary.streak, summary.reviewed_today), (3, 2));
}

#[test]
fn week_ago_and_spark() {
    let dir = tempfile::tempdir().unwrap();
    let stats = open(dir.path());
    let none = stats.summary(&now(), 0.9);
    assert!(!none.has_week_ago && none.spark.is_empty());

    for back in 0..10 {
        stats.conformity(&ago(back), back as f64 / 10.0).unwrap();
    }
    let summary = stats.summary(&now(), 0.9);
    assert_eq!((summary.week_ago, summary.has_week_ago), (0.7, true));
    assert_eq!(summary.spark, [0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1, 0.0]);
    assert_eq!(summary.spark_days.last(), Some(&now().date().to_string()));
}

#[test]
fn month_sums_per_currency() {
    let dir = tempfile::tempdir().unwrap();
    let stats = open(dir.path());
    stats.spent(&now(), "USD", 1.0).unwrap();
    stats.spent(&now(), "EUR", 0.25).unwrap();
    stats.spent(&now(), "EUR", 0.25).unwrap();
    stats.spent(&ago(19), "EUR", 2.0).unwrap();
    stats.spent(&ago(20), "EUR", 100.0).unwrap(); // last month

    let month = stats.month(&now());
    let sums: Vec<_> = month.iter().map(|m| (m.currency.as_str(), m.sum)).collect();
    assert_eq!(sums, [("EUR", 2.5), ("USD", 1.0)]);
    assert_eq!(month[0].days.len(), 20);
    assert_eq!((month[0].days[0], month[0].days[19]), (2.0, 0.5));
}

#[test]
fn saves_and_loads() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("data");
    let stats = open(&dir);
    stats.reviewed(&now(), 4).unwrap();
    stats.spent(&now(), "EUR", 0.5).unwrap();
    stats.conformity(&now(), 0.8).unwrap();

    assert_eq!(open(&dir).summary(&now(), 0.8), stats.summary(&now(), 0.8));
    assert_eq!(open(&dir).month(&now()), stats.month(&now()));

    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), hansei_files::PRIVATE_DIR);
    assert_eq!(mode(&dir.join(FILE_NAME)), hansei_files::PRIVATE_FILE);
    let raw = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
    assert!(raw.contains("hasConf: true"), "{raw}");
}

#[test]
fn seed_drops_old_days() {
    let dir = tempfile::tempdir().unwrap();
    let stats = open(dir.path());
    let day = Day {
        reviewed: 1,
        ..Day::default()
    };
    let days = [ago(0), ago(500)].map(|at| (at.date().to_string(), day.clone()));
    stats.seed(days.into()).unwrap();

    assert_eq!(open(dir.path()).lock().days.len(), 1);
}

#[test]
fn missing_fields_load() {
    let dir = tempfile::tempdir().unwrap();
    for raw in ["days:\n  2027-01-01: {}\n", "{}"] {
        fs::write(dir.path().join(FILE_NAME), raw).unwrap();
        assert!(Stats::open(dir.path()).is_ok(), "{raw}");
    }
    fs::write(dir.path().join(FILE_NAME), "days: 3").unwrap();
    assert!(matches!(Stats::open(dir.path()), Err(Error::Yaml(_))));
}

#[test]
fn json_names() {
    let json = serde_json::to_string(&Summary::default()).unwrap();
    assert_eq!(
        json,
        r#"{"conformity":0.0,"weekAgo":0.0,"hasWeekAgo":false,"reviewedToday":0,"streak":0,"spark":[],"sparkDays":[],"week":[]}"#
    );
}
