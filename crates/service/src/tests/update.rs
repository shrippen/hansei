use std::sync::atomic::AtomicUsize;

use jiff::{Span, ToSpan};

use super::fake::serve;
use super::*;

const UPDATE_FILE: &str = "update.yaml";
const EMPTY_LIST: &str = r#"{"format":1,"projects":{}}"#;

fn next_day() -> Span {
    24.hours()
}

/// A list of releases that counts how often it is read.
struct Releases {
    url: String,
    asked: Arc<AtomicUsize>,
    body: Arc<Mutex<String>>,
}

impl Releases {
    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

fn listed(version: &str) -> String {
    format!(
        r#"{{"format":1,"projects":{{"hansei":{{"version":"{version}","url":"https://example/{version}"}}}}}}"#
    )
}

fn fake_releases(body: &str) -> Releases {
    let asked = Arc::new(AtomicUsize::new(0));
    let body = Arc::new(Mutex::new(body.to_owned()));
    let (count, answer) = (Arc::clone(&asked), Arc::clone(&body));
    let url = serve(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
        ("200 OK", locked(&answer).clone())
    });
    Releases { url, asked, body }
}

/// How one start of a service looks.
#[derive(Clone)]
struct Start {
    data: PathBuf,
    url: String,
    version: &'static str,
    demo: bool,
    now: Arc<Mutex<Zoned>>,
}

impl Start {
    fn new(data: &Path, url: &str, version: &'static str) -> Self {
        Self {
            data: data.to_owned(),
            url: url.to_owned(),
            version,
            demo: false,
            now: Arc::new(Mutex::new(Zoned::now())),
        }
    }

    fn open(&self, config: &Config) -> Service {
        let now = Arc::clone(&self.now);
        let options = Options {
            version: self.version.into(),
            update_url: self.url.clone(),
            demo: self.demo,
            now: Box::new(move || locked(&now).clone()),
            ..options(&self.data)
        };
        Service::open(config.clone(), options).unwrap()
    }

    /// Opens a service as a new start does and returns the version its start page points at.
    fn hinted(&self, config: &Config) -> String {
        let s = self.open(config);
        s.home().unwrap();
        // The request runs in the background.
        eventually("still asking", || !*locked(&s.0.is_asking));
        let home = s.home().unwrap();
        s.close();
        home.update.map(|u| u.version).unwrap_or_default()
    }

    fn dismiss(&self, config: &Config, version: &str) {
        let s = self.open(config);
        s.dismiss_update(version).unwrap();
        s.close();
    }

    fn pass_a_day(&self) {
        let mut now = locked(&self.now);
        *now = now.checked_add(next_day()).unwrap();
    }
}

#[test]
fn update_hint() {
    let r = fake_releases(&listed("0.2.0"));
    let data = tempfile::tempdir().unwrap();
    let vault = hansei_testvault::new();
    let c = &vault.config;
    let mut run = Start::new(data.path(), &r.url, "0.1.0");
    let step = |run: &Start, what: &str, want: &str, asked: usize| {
        let got = run.hinted(c);
        assert!(
            got == want && r.asked() == asked,
            "{what}: shows {got:?}, asked {} times",
            r.asked()
        );
    };

    step(&run, "first start", "0.2.0", 1);
    step(&run, "same day", "0.2.0", 1);
    run.dismiss(c, "0.2.0");
    step(&run, "dismissed", "", 1);

    *locked(&r.body) = listed("0.3.0");
    run.pass_a_day();
    step(&run, "next day, next release", "0.3.0", 2);

    *locked(&r.body) = "<html>".into();
    run.pass_a_day();
    step(&run, "no answer keeps the last one", "0.3.0", 3);
    step(&run, "and is not asked again that day", "0.3.0", 3);

    run.version = "0.3.0";
    step(&run, "updated", "", 3);
}

/// Before the first release the list has no entry: nothing shows.
#[test]
fn update_silent() {
    let r = fake_releases(EMPTY_LIST);
    let data = tempfile::tempdir().unwrap();
    let vault = hansei_testvault::new();
    let got = Start::new(data.path(), &r.url, "0.1.0").hinted(&vault.config);
    assert!(
        got.is_empty() && r.asked() == 1,
        "shows {got:?}, asked {} times",
        r.asked()
    );
}

/// The hint you close is the one you saw, also when the next release came in meanwhile.
#[test]
fn dismiss_shown() {
    let r = fake_releases(&listed("0.3.0"));
    let data = tempfile::tempdir().unwrap();
    let vault = hansei_testvault::new();
    let run = Start::new(data.path(), &r.url, "0.1.0");
    run.hinted(&vault.config);
    run.dismiss(&vault.config, "0.2.0");
    assert_eq!(run.hinted(&vault.config), "0.3.0");
}

#[test]
fn update_off() {
    let r = fake_releases(&listed("0.2.0"));
    let on = hansei_testvault::new();
    let mut off = hansei_testvault::new();
    off.config.no_update_check = true;
    let cases = [
        ("settings", &off, r.url.as_str(), "0.1.0", false),
        ("demo", &on, r.url.as_str(), "0.1.0", true),
        ("no address", &on, "", "0.1.0", false),
        ("a build of your own", &on, r.url.as_str(), "dev", false),
    ];
    for (name, vault, url, version, demo) in cases {
        let data = tempfile::tempdir().unwrap();
        let run = Start {
            demo,
            ..Start::new(data.path(), url, version)
        };
        let got = run.hinted(&vault.config);
        assert!(
            got.is_empty() && r.asked() == 0,
            "{name}: shows {got:?}, asked {} times",
            r.asked()
        );
        let s = run.open(&vault.config);
        let offered = s.settings().unwrap().update_offered;
        s.close();
        assert_eq!(offered, name == "settings", "{name}: switch offered");
        assert!(
            !data.path().join(UPDATE_FILE).exists(),
            "{name}: left a file"
        );
    }
}
