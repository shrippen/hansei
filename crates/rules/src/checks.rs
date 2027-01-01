//! The single checks. Each takes one note and returns its findings in line or key order.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use hansei_vault::{Note, Vault, front_string};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use regex::Regex;

use crate::{Finding, Id};

const EXCERPT_MAX: usize = 160;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const FENCES: [&str; 2] = ["```", "~~~"];

fn fixed(pattern: &str) -> Regex {
    Regex::new(pattern).expect("fixed pattern")
}

/// Link targets and embeds, where a code name is a file name, not a mention.
static LINK_TARGET: LazyLock<Regex> = LazyLock::new(|| {
    fixed(r"\]\([^)]*\)|!?\[\[[^\]]*\]\]|<[^>]*\.(?:png|jpe?g|gif|svg|webp|pdf)>")
});
// White space is spelled out in ASCII: `\s` would also take e.g. a no-break space.
static COMPOSE_SERVICES: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?m)^[\t\n\x0c\r ]*services:[\t\n\x0c\r ]*$"));
static COMPOSE_IMAGE: LazyLock<Regex> =
    LazyLock::new(|| fixed(r"(?m)^[\t\n\x0c\r ]+image:[\t\n\x0c\r ]*[^\t\n\x0c\r ]+"));
static DAY: LazyLock<Regex> = LazyLock::new(|| fixed(r"^([0-9]{4})-([0-9]{2})-([0-9]{2})$"));

/// A note's text by line, and its lines for display.
pub(crate) struct Text<'a> {
    content: &'a str,
    pub lines: Vec<&'a str>,
    /// Without secrets; made when the first finding quotes a line.
    masked: OnceCell<String>,
}

impl<'a> Text<'a> {
    pub(crate) fn new(content: &'a str) -> Self {
        Self {
            content,
            lines: content.split('\n').collect(),
            masked: OnceCell::new(),
        }
    }

    /// A line (from 0) for display. It is masked as part of the note: only the head of a
    /// table may say that a cell is a password.
    fn excerpt(&self, at: usize) -> String {
        let masked = self
            .masked
            .get_or_init(|| hansei_redact::mask(self.content));
        excerpt(masked.split('\n').nth(at).unwrap_or_default())
    }
}

pub(crate) fn secrets(path: &str, text: &Text) -> Vec<Finding> {
    let finding = |m: hansei_redact::Match| {
        let line = text.content[..m.start].matches('\n').count();
        Finding {
            excerpt: text.excerpt(line),
            detail: m.kind.as_str().to_owned(),
            ..Finding::new(Id::Secret, path, line + 1)
        }
    };
    hansei_redact::find(text.content)
        .into_iter()
        .map(finding)
        .collect()
}

/// One old name with its whole-word pattern.
pub(crate) struct Codename {
    old: String,
    repl: String,
    re: Regex,
}

/// Builds the patterns once per check, sorted for stable output. Only a name too long for
/// the regex size limit has no pattern.
pub(crate) fn compile_names(names: &BTreeMap<String, String>) -> Vec<Codename> {
    let compile = |(old, repl): (&String, &String)| {
        Some(Codename {
            old: old.clone(),
            repl: repl.clone(),
            re: word_re(old).ok()?,
        })
    };
    names.iter().filter_map(compile).collect()
}

/// Matches `name` as a whole word, e.g. "ZeroNAS" but not "ZeroNASBackup". The groups 1 and
/// 2 hold the characters around it.
pub fn word_re(name: &str) -> Result<Regex, regex::Error> {
    let name = regex::escape(name);
    Regex::new(&format!(r"(^|[^\pL\pN_]){name}($|[^\pL\pN_])"))
}

/// Finds old names outside link targets.
pub(crate) fn codenames(path: &str, text: &Text, names: &[Codename]) -> Vec<Finding> {
    let mut out = Vec::new();
    for name in names {
        for (at, line) in text.lines.iter().enumerate() {
            if !name.re.is_match(&LINK_TARGET.replace_all(line, "")) {
                continue;
            }
            let detail = if name.repl.is_empty() {
                name.old.clone()
            } else {
                format!("{}→{}", name.old, name.repl)
            };
            out.push(Finding {
                excerpt: text.excerpt(at),
                detail,
                ..Finding::new(Id::Codename, path, at + 1)
            });
        }
    }
    out
}

/// A key that is present but empty counts as set: the owner decided to leave it open.
pub(crate) fn required(note: &Note, keys: &[String]) -> Vec<Finding> {
    keys.iter()
        .filter(|key| !note.front.contains_key(*key))
        .map(|key| Finding {
            detail: key.clone(),
            ..Finding::new(Id::Frontmatter, &note.path, 1)
        })
        .collect()
}

/// Flags a review date older than `days`. Notes without the field are left to the
/// frontmatter check, since not every folder requires it.
pub(crate) fn review(note: &Note, field: &str, days: i64, now: Timestamp) -> Option<Finding> {
    if field.is_empty() {
        return None;
    }
    let value = note.front.get(field)?;
    // Only text can be a date; `front_string` cuts off a time: "2025-1-5 10:00:00".
    value.as_str()?;
    let date = parse_date(&front_string(value))?;

    let midnight = date.to_zoned(TimeZone::UTC).ok()?.timestamp();
    let age = (now.as_second() - midnight.as_second()) / SECONDS_PER_DAY;
    if age <= days {
        return None;
    }
    Some(Finding {
        excerpt: format!("{field}: {date}"),
        detail: age.to_string(),
        ..Finding::new(Id::Review, &note.path, 1)
    })
}

/// A date written as "2026-08-03".
fn parse_date(text: &str) -> Option<Date> {
    let found = DAY.captures(text.trim())?;
    Date::new(
        found[1].parse().ok()?,
        found[2].parse().ok()?,
        found[3].parse().ok()?,
    )
    .ok()
}

pub(crate) fn dead_links(vault: &Vault, note: &Note, text: &Text) -> Vec<Finding> {
    let finding = |target: &String| {
        let link = format!("[[{target}");
        let at = text
            .lines
            .iter()
            .position(|l| l.contains(&link))
            .unwrap_or(0);
        Finding {
            excerpt: text.excerpt(at),
            detail: target.clone(),
            ..Finding::new(Id::DeadLink, &note.path, at + 1)
        }
    };
    note.links
        .iter()
        .filter(|target| !vault.link_exists(target))
        .map(finding)
        .collect()
}

/// Finds fenced blocks that look like a full compose file (services: + image:).
pub(crate) fn compose_copies(path: &str, text: &Text) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut open = None;
    for (at, line) in text.lines.iter().enumerate() {
        let line = line.trim();
        if !FENCES.iter().any(|fence| line.starts_with(fence)) {
            continue;
        }
        let Some(start) = open.take() else {
            open = Some(at);
            continue;
        };
        let block = text.lines[start + 1..at].join("\n");
        if COMPOSE_SERVICES.is_match(&block) && COMPOSE_IMAGE.is_match(&block) {
            out.push(Finding {
                excerpt: text.excerpt(start),
                detail: (at - start - 1).to_string(),
                ..Finding::new(Id::Compose, path, start + 1)
            });
        }
    }
    out
}

/// Applies `change` to the parts of `text` that are not link targets or embeds, so a
/// replacement never breaks a file reference.
/// Example: `ZeroNAS ![[ZeroNAS.png]]`, upper case → `ZERONAS ![[ZeroNAS.png]]`.
pub fn outside_links(text: &str, mut change: impl FnMut(&str) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for link in LINK_TARGET.find_iter(text) {
        out.push_str(&change(&text[last..link.start()]));
        out.push_str(link.as_str());
        last = link.end();
    }
    out.push_str(&change(&text[last..]));
    out
}

/// A line for display: secrets masked, trimmed, cut to a readable length.
fn excerpt(line: &str) -> String {
    let masked = hansei_redact::mask(line);
    let line = masked.trim();
    match line.char_indices().nth(EXCERPT_MAX) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_owned(),
    }
}
