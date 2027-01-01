use std::path::PathBuf;

use crate::args::{Accepts, Args};
use crate::{Result, say};

const USAGE: &str =
    "usage: hansei demo [--lang de|en] [--dir DIR] prepare|daemon|tui (demo build only)";

/// Runs Hansei on the demo world.
pub fn run(args: &[String]) -> Result {
    let accepts = Accepts {
        switches: &[],
        options: &["lang", "dir"],
    };
    let args = Args::parse(args, &accepts)?;
    let lang = match args.value("lang") {
        "" => "de",
        lang => lang,
    };
    let dir = match args.value("dir") {
        "" => hansei_demo::default_dir(lang),
        dir => PathBuf::from(dir),
    };
    match args.rest.first().map_or("tui", String::as_str) {
        "prepare" => hansei_demo::prepare(&dir, lang),
        "daemon" => hansei_demo::daemon(&dir, lang),
        "tui" => hansei_demo::tui(&dir, lang),
        _ => say(USAGE),
    }
}
