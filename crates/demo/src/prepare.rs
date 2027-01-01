//! Writes the vault, the settings and the batches of the demo.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use hansei_batch::{
    Batch, Decision, File, Message, Scope, Status, Store, Suggestion, Usage, Version, new_id,
};
use hansei_config::{Config, Rulebook, Style};
use hansei_diff::{Hunk, compare};
use hansei_service::Api;
use hansei_stats::{Day, Stats};
use jiff::{SignedDuration, Timestamp, ToSpan, Zoned};
use regex::{Captures, Regex};

use crate::world::{BatchDef, FileDef, MessageDef, World};
use crate::{MARKER, Result, data, now, open, settings};

const THEME_VAR: &str = "DEMO_THEME";
const FORCE_VAR: &str = "HANSEI_DEMO_FORCE";
/// Between two messages of a thread.
const MESSAGE_GAP: SignedDuration = SignedDuration::from_mins(3);
const DAYS_IN_WEEK: i64 = 7;

/// E.g. `{{day:-3}}`, counted from the Monday of this week.
static DAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{day:(-?\d+)\}\}").expect("the pattern is fixed"));

/// Writes the demo into `dir`, replacing what is there.
pub fn prepare(dir: &Path, lang: &str) -> Result {
    let is_demo = dir.to_string_lossy().contains(MARKER);
    if !is_demo && env::var_os(FORCE_VAR).is_none_or(|force| force.is_empty()) {
        let why = format!("refusing to replace a folder whose name does not contain {MARKER}");
        return Err(why.into());
    }
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    let world = World::load()?;
    let vault = dir.join("vault");
    write_notes(&world, &vault, lang)?;
    write_settings(&world, dir, &vault, lang)?;
    let mut store = Store::open(&data(dir))?;
    for (at, def) in world.batches.iter().enumerate() {
        store.put(batch(&world, at, def, &vault, lang)?)?;
    }
    drop(store);
    seed_stats(&world, &data(dir))?;
    accept_done(world, dir, lang)
}

fn write_notes(world: &World, vault: &Path, lang: &str) -> Result {
    let notes = [&world.rulebook, &world.agent].into_iter();
    for note in notes.chain(&world.notes).chain(&world.private) {
        let path = vault.join(&note.path);
        fs::create_dir_all(path.parent().unwrap_or(vault))?;
        fs::write(path, with_dates(note.content.to(lang))?)?;
    }
    Ok(())
}

fn with_dates(text: &str) -> Result<String> {
    let today = now().date();
    let monday = today.checked_sub(i64::from(today.weekday().to_monday_zero_offset()).days())?;
    let date = |found: &Captures| {
        let days: i64 = found[1].parse().unwrap_or_default();
        let day = monday.checked_add(days.days());
        day.map_or_else(|_| found[0].to_owned(), |day| day.to_string())
    };
    Ok(DAY.replace_all(text, date).into_owned())
}

fn write_settings(world: &World, dir: &Path, vault: &Path, lang: &str) -> Result {
    let (rulebook, agent) = (world.rulebook.path.clone(), world.agent.path.clone());
    let mut config = Config::new(&settings(dir), &vault.to_string_lossy());
    config.allow.clone_from(&world.allow);
    config.block.clone_from(&world.block);
    config.language = lang.to_owned();
    config.default_rules = vec![agent.clone()];
    config.rulebooks = vec![Rulebook {
        folder: "IT".to_owned(),
        files: Some(vec![rulebook, agent]),
    }];
    config.checks.codenames = world.codenames();
    config.checks.required.clone_from(&world.required);
    config.checks.review_field.clone_from(&world.review.field);
    config.checks.review_days = world.review.days;
    let providers = world.providers.iter();
    config.providers = providers.map(|provider| provider.to_provider()).collect();
    config.provider.clone_from(&world.provider);
    config.style = match env::var(THEME_VAR).as_deref() {
        Ok("kante") => Style::Kante,
        Ok("kante-light") => Style::KanteLight,
        _ => Style::System, // as in every install
    };
    config.local_only.clone_from(&world.local_only);
    Ok(config.save()?)
}

/// A batch with its versions, decisions and thread. It was made some time before the next one,
/// or on its own day if it is done.
fn batch(world: &World, at: usize, def: &BatchDef, vault: &Path, lang: &str) -> Result<Batch> {
    let created = if def.done {
        now().checked_add(def.day.days())?.timestamp()
    } else {
        let later = i64::try_from(world.batches.len() - at)?;
        let gap = SignedDuration::from_mins(later * world.batch_spacing_min);
        now().timestamp().checked_sub(gap)?
    };
    let text = |text: &crate::world::Text| text.to(lang).to_owned();
    let mut batch = Batch {
        id: id(def),
        title: text(&def.title),
        topic: text(&def.topic),
        instruction: text(&def.instruction),
        summary: text(&def.summary),
        source: def.source,
        provider: world.provider.clone(),
        status: Status::Review,
        created,
        usage: Usage {
            input: def.usage.input,
            output: def.usage.output,
            ..Usage::default()
        },
        ..Batch::default()
    };
    for file in &def.files {
        batch.files.push(proposal(file, vault, lang, created)?);
    }
    let mut time = created;
    for message in &def.thread {
        time = time.checked_add(MESSAGE_GAP)?;
        let message = thread_message(&batch, message, lang, time);
        batch.add_message(message);
    }
    let suggestions = def.suggestions.iter().map(|suggestion| Suggestion {
        id: new_id(),
        text: text(&suggestion.text),
        count: suggestion.count,
        ..Suggestion::default()
    });
    batch.suggestions = suggestions.collect();
    batch.updated = time.checked_add(MESSAGE_GAP)?;
    Ok(batch)
}

fn id(def: &BatchDef) -> String {
    format!("demo-{}", def.id)
}

fn proposal(def: &FileDef, vault: &Path, lang: &str, created: Timestamp) -> Result<File> {
    let base = fs::read_to_string(vault.join(&def.path))?;
    let mut file = File::new(&def.path, &base, true);
    def.summary.to(lang).clone_into(&mut file.summary);
    for version in &def.versions {
        let edits = version.edits.get(lang).into_iter().flatten();
        let content = edits.fold(base.clone(), |text, (from, to)| text.replacen(from, to, 1));
        file.add_version(Version {
            content,
            author: version.author,
            note: version.note.clone(),
            changes: version.changes.get(lang).cloned().unwrap_or_default(),
            created,
            ..Version::default()
        });
    }
    let diff = file.diff();
    for hunk in def.accept.iter().filter_map(|at| diff.hunks.get(*at)) {
        file.decide(&hunk.id, Decision::Accepted);
    }
    Ok(file)
}

fn thread_message(batch: &Batch, def: &MessageDef, lang: &str, created: Timestamp) -> Message {
    let file = batch.file(&def.path).filter(|_| def.scope == Scope::Hunk);
    Message {
        role: def.role,
        text: def.text.to(lang).to_owned(),
        scope: def.scope,
        path: def.path.clone(),
        hunk: file
            .and_then(|file| hunk_now(file, def.hunk))
            .unwrap_or_default(),
        quick: def.quick.clone(),
        question: def.question,
        created,
        ..Message::default()
    }
}

/// The ID that change `at` of the first version has in the current one.
fn hunk_now(file: &File, at: usize) -> Option<String> {
    let first = compare(&file.base, &file.versions.first()?.content);
    let first: &Hunk = first.hunks.get(at)?;
    let diff = file.diff();
    let same = diff.hunks.iter().find(|h| h.old_lines == first.old_lines);
    Some(same.unwrap_or(first).id.clone())
}

/// The history of the last weeks and the review streak.
fn seed_stats(world: &World, data: &Path) -> Result {
    let today = now();
    let before = |days: i64| -> Result<String> {
        let day: Zoned = today.checked_sub(days.days())?;
        Ok(day.date().to_string())
    };
    let mut days: BTreeMap<String, Day> = BTreeMap::new();
    for (left, share) in (1..).zip(world.conformity_history.iter().rev()) {
        let day = days.entry(before(left * DAYS_IN_WEEK / 2)?).or_default();
        day.conformity = *share;
        day.has_conf = true;
    }
    for (left, count) in (0..).zip(world.reviewed_days.iter().rev()) {
        days.entry(before(left)?).or_default().reviewed = *count;
    }
    Ok(Stats::open(data)?.seed(days)?)
}

/// Accepts the done batches through the service, so the vault and the journal fit.
fn accept_done(world: World, dir: &Path, lang: &str) -> Result {
    let done = world.batches.iter().filter(|def| def.done);
    let done: Vec<String> = done.map(id).collect();
    let service = open(dir, lang, world)?;
    let accepted = done.iter().try_for_each(|id| -> Result {
        for file in service.batch(id)?.batch.files {
            service.decide_file(id, &file.path, Decision::Accepted)?;
        }
        Ok(())
    });
    service.close();
    accepted
}
