//! Builds a vault from the shared Studio Weber world (`it_docs`) and runs Hansei on it with a
//! scripted AI, for screenshots. Only a build with the feature `demo` holds it;
//! `scripts/check-release.sh` checks that a release does not.

mod prepare;
mod script;
#[cfg(test)]
mod tests;
mod world;

use std::env;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use hansei_config::Config;
use hansei_rpc::Server;
use hansei_service::{Api, Options, Service};
use hansei_tui::Stop;
use jiff::Zoned;
use jiff::civil::Date;

pub use prepare::prepare;
use world::World;

/// `scripts/check-release.sh` looks for this text.
const MARKER: &str = "hansei-demo";
const TODAY_VAR: &str = "DEMO_TODAY";
const RUNTIME_VAR: &str = "XDG_RUNTIME_DIR";

pub type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

/// `$XDG_RUNTIME_DIR/hansei-demo-LANG`.
pub fn default_dir(lang: &str) -> PathBuf {
    let base = env::var_os(RUNTIME_VAR).filter(|dir| !dir.is_empty());
    base.map_or_else(env::temp_dir, PathBuf::from)
        .join(format!("{MARKER}-{lang}"))
}

/// Serves the demo on the socket in its folder.
pub fn daemon(dir: &Path, lang: &str) -> Result {
    let service = open_prepared(dir, lang)?;
    let server = Server::listen(Arc::new(service.clone()), &dir.join("hansei.sock"))?;
    let result = server.serve();
    service.close();
    Ok(result?)
}

/// The terminal interface on the demo.
pub fn tui(dir: &Path, lang: &str) -> Result {
    let service = open_prepared(dir, lang)?;
    let style = service.status()?.style;
    let api: Arc<dyn Api> = Arc::new(service.clone());
    let result = hansei_tui::run(&api, lang, style, &Stop::default());
    service.close();
    Ok(result?)
}

fn open_prepared(dir: &Path, lang: &str) -> Result<Service> {
    if !settings(dir).exists() {
        prepare(dir, lang)?;
    }
    open(dir, lang, World::load()?)
}

/// Starts the service with the scripted AI; everything lies in the demo's folder.
fn open(dir: &Path, lang: &str, world: World) -> Result<Service> {
    let world = Arc::new(world);
    let spoken = lang.to_owned();
    let options = Options {
        data_dir: data(dir),
        lang: lang.to_owned(),
        version: "demo".to_owned(),
        demo: true,
        now: Box::new(now),
        providers: Box::new(move |provider, _| {
            let script = script::new(&provider.name, &spoken, Arc::clone(&world));
            Ok(Arc::new(script))
        }),
        ..Options::default()
    };
    Ok(Service::open(Config::load(&settings(dir))?, options)?)
}

fn settings(dir: &Path) -> PathBuf {
    dir.join("config.yaml")
}

fn data(dir: &Path) -> PathBuf {
    dir.join("data")
}

/// Now, on the day in `$DEMO_TODAY` if there is one.
fn now() -> Zoned {
    let now = Zoned::now();
    let day = env::var(TODAY_VAR).ok();
    let Some(day) = day.and_then(|day| day.parse::<Date>().ok()) else {
        return now;
    };
    now.with().date(day).build().unwrap_or(now)
}
