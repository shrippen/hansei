//! The commands for scripts and the start of the terminal interface.

use std::env;
use std::io::{self, BufRead, Write, stderr};
use std::path::{Component, Path, PathBuf, absolute};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use hansei_config::{Config, default_path};
use hansei_rpc::{Server, socket_path};
use hansei_service::{BatchView, FindingsView, Freshness, TaskInput};
use hansei_tui::Stop;
use serde::Serialize;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

use crate::args::{Accepts, Args};
use crate::connect::Session;
use crate::detach::ensure_daemon;
use crate::{Result, say};

const WAIT_POLL: Duration = Duration::from_secs(1);
const KEY_USAGE: &str = "usage: hansei key set|delete NAME";

/// Whether a command stays until the AI has finished.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Yes,
    No,
}

pub fn tui() -> Result {
    let session = Session::open()?;
    // In this process: serve the socket too, so the KDE app and scripts can join.
    let server = session
        .own
        .as_ref()
        .and_then(|_| Server::listen(Arc::clone(&session.api), &socket_path()).ok());
    if let Some(server) = server.clone() {
        thread::spawn(move || server.serve());
    }

    // Ending from outside leaves the terminal and the data folder in order, too.
    let stop = Stop::default();
    signal_hook::flag::register(SIGINT, Arc::clone(&stop.interrupt))?;
    for signal in [SIGTERM, SIGHUP] {
        signal_hook::flag::register(signal, Arc::clone(&stop.end))?;
    }
    let status = session.api.status()?;
    let result = hansei_tui::run(&session.api, &status.lang, status.style, &stop);
    if let Some(server) = server {
        server.close();
    }
    Ok(result?)
}

/// Writes the first settings.
pub fn init(args: &[String]) -> Result {
    let accepts = Accepts {
        switches: &["force"],
        options: &["vault", "allow", "block"],
    };
    let args = Args::parse(args, &accepts)?;
    let path = default_path();
    if path.exists() && !args.has("force") {
        let path = path.display();
        return Err(format!("{path} exists (use --force to overwrite)").into());
    }
    if args.value("vault").is_empty() {
        return Err("--vault is required".into());
    }
    let vault = tidy(&absolute(expand(args.value("vault")))?);
    // What is not UTF-8 in an argument arrives as this character.
    let readable = vault
        .to_str()
        .filter(|vault| !vault.contains(char::REPLACEMENT_CHARACTER));
    let Some(vault) = readable else {
        return Err("the path of the vault is not UTF-8".into());
    };
    let mut config = Config::new(&path, vault);
    config.allow = args.list("allow");
    config.block = args.list("block");
    config.validate()?;
    config.save()?;
    say(format!("wrote {}", path.display()))
}

/// Without "..", "." and a slash at the end: others compare paths with that of the vault.
fn tidy(path: &Path) -> PathBuf {
    let mut tidy = PathBuf::new();
    for part in path.components() {
        if part == Component::ParentDir {
            tidy.pop();
        } else {
            tidy.push(part);
        }
    }
    tidy
}

/// "~/x" as a path in the home folder.
fn expand(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => path.into(),
    }
}

pub fn findings(args: &[String]) -> Result {
    let accepts = Accepts {
        switches: &["json"],
        options: &["batch"],
    };
    let args = Args::parse(args, &accepts)?;
    let session = Session::open()?;
    let rule = args.value("batch");
    if !rule.is_empty() {
        let id = session.api.finding_batch(rule, "")?.id;
        return follow(&session, &id, Wait::No);
    }
    let view = session.api.findings(Freshness::Fresh)?;
    if args.has("json") {
        return say_json(&view);
    }
    list_findings(&view)?;
    let error = view.andon.map(|andon| andon.error);
    if let Some(error) = error.filter(|error| !error.is_empty()) {
        writeln!(stderr(), "{error}")?;
    }
    Ok(())
}

fn list_findings(view: &FindingsView) -> Result {
    const PERCENT: f64 = 100.0;
    let report = &view.report;
    let conformity = report.conformity * PERCENT;
    say(format!("{} notes, {conformity:.0} % conform", report.notes))?;
    for found in &report.summary {
        let title = view.titles.get(&found.rule).map_or("", String::as_str);
        let (count, notes) = (found.count, found.paths.len());
        say(format!("{title:<32} {count:>4}  ({notes} notes)"))?;
    }
    for f in &report.findings {
        if f.id.is_empty() {
            say(format!("  {}:{}  {}  {}", f.path, f.line, f.rule, f.detail))?;
            continue;
        }
        // From Andon: a stack or a note, no line.
        let detail = format!("{}  {}", f.detail, f.excerpt);
        say(format!("  {}  {}", f.id, detail.trim()))?;
    }
    Ok(())
}

pub fn task(args: &[String]) -> Result {
    let accepts = Accepts {
        switches: &["wait", "detach"],
        options: &["in", "provider"],
    };
    let args = Args::parse(args, &accepts)?;
    let text = args.rest.join(" ").trim().to_owned();
    if text.is_empty() {
        return Err("task text missing".into());
    }
    if args.has("detach") {
        ensure_daemon()?;
    }
    let session = Session::open()?;
    let batch = session.api.task(TaskInput {
        instruction: text,
        scope: args.list("in"),
        provider: args.value("provider").to_owned(),
        find_only: false,
    })?;
    let wait = if args.has("wait") {
        Wait::Yes
    } else {
        Wait::No
    };
    follow(&session, &batch.id, wait)
}

/// Prints the ID of a started batch and, if asked, waits for its result. A run in this
/// process ends with it, so without a daemon the command always waits.
fn follow(session: &Session, id: &str, wait: Wait) -> Result {
    say(id)?;
    if wait == Wait::No && session.own.is_none() {
        return Ok(());
    }
    loop {
        let BatchView { batch, .. } = session.api.batch(id)?;
        let is_over = !batch.running && !batch.revising;
        if is_over && batch.status != hansei_batch::Status::Working {
            let (status, counts) = (name(&batch.status), &batch.counts);
            let (title, files, hunks) = (&batch.title, counts.files, counts.hunks);
            say(format!("{status}: {title} ({files} files, {hunks} hunks)"))?;
            if !batch.error.is_empty() {
                say(&batch.error)?;
            }
            return Ok(());
        }
        thread::sleep(WAIT_POLL);
    }
}

pub fn batches(args: &[String]) -> Result {
    let accepts = Accepts {
        switches: &["json"],
        options: &[],
    };
    let args = Args::parse(args, &accepts)?;
    let list = Session::open()?.api.batches()?;
    if args.has("json") {
        return say_json(&list);
    }
    for b in list {
        let (column, counts) = (name(&b.column), &b.counts);
        let (id, topic, title) = (&b.id, &b.topic, &b.title);
        let (done, files) = (counts.done, counts.files);
        say(format!(
            "{id}  {column:<9} {topic:<10} {title} ({done}/{files} files)"
        ))?;
    }
    Ok(())
}

pub fn key(args: &[String]) -> Result {
    let [action, name] = args else {
        return Err(KEY_USAGE.into());
    };
    let key = match action.as_str() {
        "set" => read_key()?,
        "delete" => String::new(),
        _ => return Err(KEY_USAGE.into()),
    };
    Ok(Session::open()?.api.set_key(name, &key)?)
}

fn read_key() -> Result<String> {
    write!(stderr(), "key: ")?;
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        return Err("no key on stdin".into());
    }
    Ok(line.trim().to_owned())
}

pub fn import() -> Result {
    let session = Session::open()?;
    let count = session.api.import()?;
    let lang = session.api.status()?.lang;
    let text = hansei_i18n::t(hansei_i18n::lang(&lang), "importSummary", &[]);
    say(format!("{text} {count}"))
}

/// The name of a status or column as in the JSON answers.
fn name(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    value.as_str().unwrap_or_default().to_owned()
}

fn say_json(value: &impl Serialize) -> Result {
    say(serde_json::to_string_pretty(value)?)
}
