use std::collections::HashMap;
use std::fmt::{self, Display, Formatter};
use std::time::Duration;

use jiff::SignedDuration;

/// Arguments that make no sense.
#[derive(Debug)]
pub struct BadArgs(String);

impl Display for BadArgs {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BadArgs {}

/// What a command takes: switches stand alone, options have a value.
pub struct Accepts {
    pub switches: &'static [&'static str],
    pub options: &'static [&'static str],
}

/// The arguments of a command. Options come first, with one or two dashes, as `--in IT` or
/// `--in=IT`; the rest starts at the first other word or after `--`.
#[derive(Debug, Default)]
pub struct Args {
    given: HashMap<String, String>,
    pub rest: Vec<String>,
}

impl Args {
    pub fn parse(args: &[String], accepts: &Accepts) -> Result<Self, BadArgs> {
        let mut parsed = Self::default();
        let mut words = args.iter();
        while let Some(word) = words.next() {
            if word == "--" {
                break;
            }
            let Some(option) = word.strip_prefix('-').filter(|name| !name.is_empty()) else {
                parsed.rest.push(word.clone());
                break;
            };
            let option = option.strip_prefix('-').unwrap_or(option);
            let (name, value) = match option.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (option, None),
            };
            let value = if accepts.options.contains(&name) {
                value.or_else(|| words.next().cloned())
            } else if accepts.switches.contains(&name) && value.is_none() {
                Some(String::new())
            } else {
                return Err(BadArgs(format!(
                    "unknown option {word}, see \"hansei help\""
                )));
            };
            let Some(value) = value else {
                return Err(BadArgs(format!("{word} needs a value")));
            };
            parsed.given.insert(name.to_owned(), value);
        }
        parsed.rest.extend(words.cloned());
        Ok(parsed)
    }

    pub fn has(&self, switch: &str) -> bool {
        self.given.contains_key(switch)
    }

    /// The value of an option, empty without one.
    pub fn value(&self, option: &str) -> &str {
        self.given.get(option).map_or("", String::as_str)
    }

    /// The items of a list like "IT,Projekte".
    pub fn list(&self, option: &str) -> Vec<String> {
        let items = self.value(option).split(',').map(str::trim);
        let items = items.filter(|item| !item.is_empty());
        items.map(str::to_owned).collect()
    }

    /// A time like "15m" or "1h30m"; None without one and for 0.
    pub fn time(&self, option: &str) -> Result<Option<Duration>, BadArgs> {
        let text = self.value(option);
        if matches!(text, "" | "0") {
            return Ok(None);
        }
        let time = text.parse::<SignedDuration>().ok();
        let time = time.and_then(|time| Duration::try_from(time).ok());
        let Some(time) = time else {
            return Err(BadArgs(format!("--{option}: {text:?} is no time like 15m")));
        };
        Ok(Some(time).filter(|time| !time.is_zero()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCEPTS: Accepts = Accepts {
        switches: &["wait"],
        options: &["in", "idle"],
    };

    fn parse(line: &str) -> Result<Args, BadArgs> {
        let words: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        Args::parse(&words, &ACCEPTS)
    }

    #[test]
    fn reads_options_and_text() {
        let args = parse("-wait --in=IT, a --in b").unwrap();
        assert!(args.has("wait"));
        assert_eq!(args.list("in"), ["IT"]);
        assert_eq!(args.rest, ["a", "--in", "b"]);

        let args = parse("--in IT,Neu -- --wait").unwrap();
        assert!(!args.has("wait"));
        assert_eq!(args.list("in"), ["IT", "Neu"]);
        assert_eq!(args.rest, ["--wait"]);
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        for line in ["--nope", "--in", "--wait=x"] {
            assert!(parse(line).is_err(), "{line}");
        }
    }

    #[test]
    fn reads_times() {
        let time = |line: &str| parse(line).unwrap().time("idle");
        assert_eq!(time("").unwrap(), None);
        assert_eq!(time("--idle 0").unwrap(), None);
        assert_eq!(time("--idle 0s").unwrap(), None);
        let quarter = Duration::from_secs(900);
        assert_eq!(time("--idle 15m").unwrap(), Some(quarter));
        assert_eq!(time("--idle 1h30m").unwrap(), Some(quarter * 6));
        assert!(time("--idle 15").is_err());
        assert!(time("--idle -5m").is_err());
    }
}
