use std::env;
use std::sync::Arc;

use hansei_config::{Config, Error as ConfigError, default_path};
use hansei_rpc::{Client, socket_path};
use hansei_service::{Api, Error as ServiceError, Options, Service};

use crate::{Result, VERSION};

/// `0` keeps Hansei from asking for releases.
const UPDATE_VAR: &str = "HANSEI_UPDATE_CHECK";
const OFF: &str = "0";

/// The daemon that runs, or the service in this process. Dropping it closes the latter.
pub struct Session {
    pub api: Arc<dyn Api>,
    /// None with a daemon.
    pub own: Option<Service>,
}

impl Session {
    pub fn open() -> Result<Self> {
        if let Ok(client) = Client::dial(&socket_path()) {
            return Ok(Self {
                api: Arc::new(client),
                own: None,
            });
        }
        let service = Service::open(load_config()?, options());
        let service = service.map_err(|error| match error {
            ServiceError::Busy => {
                "another Hansei process holds the data folder, but its socket does not answer"
                    .into()
            }
            error => Box::<dyn std::error::Error>::from(error),
        })?;
        Ok(Self {
            api: Arc::new(service.clone()),
            own: Some(service),
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(service) = &self.own {
            service.close();
        }
    }
}

/// The settings; if there are none yet, the error names the first step.
pub fn load_config() -> Result<Config> {
    Config::load(&default_path()).map_err(|error| match error {
        ConfigError::NotFound(_) => {
            format!("{error}\nstart with: hansei init --vault ~/Obsidian/Vault --allow IT").into()
        }
        error => error.into(),
    })
}

/// How a normal run works.
pub fn options() -> Options {
    Options {
        version: VERSION.to_owned(),
        update_url: update_url(env::var(UPDATE_VAR).ok().as_deref()).to_owned(),
        ..Options::default()
    }
}

fn update_url(switch: Option<&str>) -> &'static str {
    if switch == Some(OFF) {
        ""
    } else {
        hansei_update::URL
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_switch() {
        for on in [None, Some(""), Some("1")] {
            assert_eq!(update_url(on), hansei_update::URL);
        }
        assert_eq!(update_url(Some("0")), "");
    }
}
