//! The demo AI: fixed edits for the tasks the demo data invites.

use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::Duration;

use hansei_llm::{Call, Cancel, Error, Prompt, Script};
use regex::{NoExpand, Regex};
use serde_json::json;

use crate::world::World;

const STEP: Duration = Duration::from_millis(450);
const FEEDBACK: &str = "New feedback";
const MAX_TITLE: usize = 40;

static SECRET_LINE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?m)^(\s*-\s*[^:\n]*(?:Passwort|Token|Key)[^:\n]*:\s*)⟦GEHEIM_\d+⟧"));
static NOTE_LINE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?m)^(\S.*\.md) \("));
static BATCH_FILE: LazyLock<Regex> = LazyLock::new(|| regex(r#"<file path="([^"]+)""#));

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is fixed")
}

/// What a task is about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Secrets,
    Names,
    Switch,
    Borg,
    Generic,
}

impl Kind {
    /// Only the new feedback decides; the history above it names older topics too.
    fn of(prompt: &str) -> Self {
        let feedback = prompt.rfind(FEEDBACK).map(|at| prompt[at..].to_lowercase());
        if let Some(feedback) = feedback {
            return if feedback.contains("borg") {
                Self::Borg
            } else {
                Self::Generic
            };
        }
        let task = prompt.to_lowercase();
        let names = |words: &[&str]| words.iter().any(|word| task.contains(word));
        match () {
            () if names(&["secret", "passw"]) => Self::Secrets,
            () if names(&["codenam", "code name"]) => Self::Names,
            () if names(&["switch"]) => Self::Switch,
            () => Self::Generic,
        }
    }

    /// Its name in the world.
    fn key(self) -> &'static str {
        match self {
            Self::Secrets => "secrets",
            Self::Names => "names",
            Self::Switch => "switch",
            Self::Borg => "borg",
            Self::Generic => "generic",
        }
    }
}

pub fn new(name: &str, lang: &str, world: Arc<World>) -> Script {
    let lang = lang.to_owned();
    Script::new(name, move |cancel, prompt, call| {
        play(&world, &lang, cancel, prompt, call)
    })
}

fn play(
    world: &World,
    lang: &str,
    cancel: &Cancel,
    prompt: &Prompt,
    call: &mut Call,
) -> Result<String, Error> {
    let prompt = prompt.prompt;
    let is_revision = prompt.contains(FEEDBACK);
    let kind = Kind::of(prompt);
    let reply = world.ai_script.replies.get(kind.key());
    let reply = reply.map_or("", |reply| reply.to(lang));

    // A revision starts from the proposals of the batch, a new task from the notes.
    let (read, list, line) = if is_revision {
        ("read_proposal", prompt.to_owned(), &*BATCH_FILE)
    } else {
        let list = call("list_notes", json!({"folder": ""})).0;
        ("read_note", list, &*NOTE_LINE)
    };
    thread::sleep(STEP);
    let mut changed = 0;
    for found in line.captures_iter(&list) {
        let path = &found[1];
        if cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        // Rulebooks and history stay as they are, as the real AI is told.
        let is_left_alone = path.ends_with("Design.md") || path.ends_with("agent.md");
        if is_left_alone || path.contains("/deprecated/") {
            continue;
        }
        let (content, is_error) = call(read, json!({"path": path}));
        let next = edit(world, kind, &content);
        if is_error || next == content {
            continue;
        }
        thread::sleep(STEP);
        let proposal = json!({
            "path": path, "content": next, "summary": reply,
            "changes": [{"reason": reply, "rule": "Design.md"}],
        });
        let (_, is_refused) = call("propose_edit", proposal);
        changed += usize::from(!is_refused);
    }

    if changed == 0 && !is_revision {
        let question = world.ai_script.replies.get("question");
        let question = question.map_or("", |question| question.to(lang));
        call("ask_user", json!({"question": question}));
    }
    let other = topic(world, "other", lang);
    let finish = json!({
        "title": title(prompt).unwrap_or(other),
        "topic": topic(world, kind.key(), lang),
        "summary": reply,
        "reply": reply,
    });
    call("finish", finish);
    Ok(reply.to_owned())
}

fn edit(world: &World, kind: Kind, content: &str) -> String {
    let script = &world.ai_script;
    match kind {
        Kind::Secrets => {
            let keep_start =
                |found: &regex::Captures| format!("{}{}", &found[1], script.secret_value);
            SECRET_LINE.replace_all(content, keep_start).into_owned()
        }
        Kind::Names => {
            let hosts = world.hosts.iter();
            hosts.fold(content.to_owned(), |text, host| {
                text.replace(&host.old, &host.name)
            })
        }
        Kind::Switch => content.replace(&script.switch.from, &script.switch.to),
        Kind::Borg => script.borg.iter().fold(content.to_owned(), |text, swap| {
            let line = regex(&format!(r"(?m)^{}[^\n]*", regex::escape(&swap.from)));
            line.replace_all(&text, NoExpand(&swap.to)).into_owned()
        }),
        Kind::Generic => content.to_owned(),
    }
}

fn topic(world: &World, key: &str, lang: &str) -> String {
    let topics = &world.ai_script.topics;
    let topic = topics.get(key).or_else(|| topics.get("other"));
    topic.map_or("", |topic| topic.to(lang)).to_owned()
}

/// The first sentence of the task, shortened; None without one.
fn title(prompt: &str) -> Option<String> {
    let task = prompt.rsplit('\n').next().unwrap_or_default();
    let title = task.split('.').next().unwrap_or_default().trim();
    if title.is_empty() {
        return None;
    }
    let short: String = title.chars().take(MAX_TITLE).collect();
    if short.len() == title.len() {
        return Some(short);
    }
    Some(short + "…")
}
