//! Hansei reviews AI edits of an Obsidian vault.
//!
//! ```text
//! hansei                      terminal interface (uses the daemon if one runs)
//! hansei daemon               JSON-RPC service for the KDE app
//! hansei init --vault PATH    write a first config
//! hansei befunde [--json]     rule findings without AI, and those of Andon
//! hansei auftrag TEXT         start an AI task (scriptable, e.g. from a timer)
//! hansei batches [--json]     list batches
//! hansei key set NAME         store an API key (read from stdin)
//! hansei import               read the old review-queue/
//! ```

mod args;
mod commands;
mod connect;
mod daemon;
#[cfg(feature = "demo")]
mod demo;
mod detach;

use std::error::Error;
use std::fmt::Display;
use std::io::{self, Write, stderr, stdout};
use std::process::ExitCode;

use args::BadArgs;

/// Set when it is built (`HANSEI_VERSION=1.0.0 cargo build`).
const VERSION: &str = match option_env!("HANSEI_VERSION") {
    Some(version) => version,
    None => "dev",
};
const EXIT_USAGE: u8 = 2;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let Err(error) = run(&args) else {
        return ExitCode::SUCCESS;
    };
    if is_broken_pipe(error.as_ref()) {
        return ExitCode::SUCCESS; // the reader has seen enough, e.g. `hansei befunde | head`
    }
    if let Some(BadArgs::Help) = error.downcast_ref() {
        let _ = usage();
        return ExitCode::SUCCESS;
    }
    let _ = writeln!(stderr(), "hansei: {error}");
    if error.is::<BadArgs>() {
        return EXIT_USAGE.into();
    }
    ExitCode::FAILURE
}

fn run(args: &[String]) -> Result {
    let Some((command, args)) = args.split_first() else {
        return commands::tui();
    };
    match command.as_str() {
        "tui" => commands::tui(),
        "daemon" => daemon::run(args),
        "init" => commands::init(args),
        "befunde" | "findings" => commands::findings(args),
        "auftrag" | "task" => commands::task(args),
        "batches" => commands::batches(args),
        "key" => commands::key(args),
        "import" => commands::import(),
        #[cfg(feature = "demo")]
        "demo" => demo::run(args),
        "version" | "--version" => say(format!("hansei {VERSION}")),
        "help" | "-h" | "--help" => usage(),
        unknown => {
            usage()?;
            Err(format!("unknown command {unknown:?}").into())
        }
    }
}

fn usage() -> Result {
    let socket = hansei_rpc::socket_path();
    say(format!(
        r#"hansei {VERSION}

  hansei                          terminal interface
  hansei daemon [--idle 10m]      service for the KDE app (socket {})
  hansei init --vault PATH [--allow IT] [--block Diary,…]
  hansei befunde [--json]         rule findings without AI, and those of Andon
  hansei befunde --batch RULE     make a batch from the findings of a rule, e.g. docs.drift
  hansei auftrag [--in IT/Netzwerk,…] [--provider NAME] [--wait | --detach] TEXT
  hansei batches [--json]
  hansei key set NAME             store an API key (or for "andon", "andon-webhook") from stdin in the keyring
  hansei import                   read the old review-queue/ (import_queue in the config)"#,
        socket.display()
    ))
}

/// Writes a line of output.
fn say(line: impl Display) -> Result {
    Ok(writeln!(stdout(), "{line}")?)
}

fn is_broken_pipe(error: &(dyn Error + 'static)) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::BrokenPipe)
}
