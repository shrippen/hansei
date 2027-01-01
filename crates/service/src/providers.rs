use std::env;
use std::sync::Arc;

use hansei_config::{Provider as Settings, ProviderKind};
use hansei_llm::{Claude, OpenAi, Provider, is_local_url};
use hansei_secrets::Keys;

use crate::service::locked;
use crate::{Error, ProviderView, Result, Service};

const CLAUDE_KEY_VAR: &str = "ANTHROPIC_API_KEY";

/// Builds a provider from its settings; tests and the demo replace it.
pub type Factory = Box<dyn Fn(&Settings, &dyn Keys) -> Result<Arc<dyn Provider>> + Send + Sync>;

/// Builds the real providers.
pub fn default_provider(settings: &Settings, keys: &dyn Keys) -> Result<Arc<dyn Provider>> {
    // No key or no keyring (e.g. no session bus): the SDK looks for credentials itself.
    let key = keys.get(&settings.name).unwrap_or_default();
    match &settings.kind {
        ProviderKind::Anthropic => Ok(Arc::new(Claude::new(settings.clone(), key))),
        ProviderKind::OpenAi => Ok(Arc::new(OpenAi::new(settings.clone(), key))),
        other => Err(Error::Text(format!(
            "provider kind {:?} is not available in this build",
            other.as_str()
        ))),
    }
}

impl Service {
    /// Returns (and keeps) the provider with that name; empty means the default one.
    pub(crate) fn provider(&self, name: &str) -> Result<Arc<dyn Provider>> {
        // Locked before the settings are read: changed ones must not meet an old provider.
        let mut providers = locked(&self.0.providers);
        let config = self.config();
        let name = if name.is_empty() {
            &config.provider
        } else {
            name
        };
        if let Some(provider) = providers.get(name) {
            return Ok(Arc::clone(provider));
        }
        let settings = config
            .provider_by_name(name)
            .ok_or_else(|| Error::Text(format!("provider {name:?} is not configured")))?;
        let provider = (self.0.options.providers)(settings, self.0.options.keys.as_ref())?;
        providers.insert(name.to_owned(), Arc::clone(&provider));
        Ok(provider)
    }

    pub(crate) fn provider_views(&self) -> Vec<ProviderView> {
        let config = self.config();
        config
            .providers
            .iter()
            .map(|settings| ProviderView {
                name: settings.name.clone(),
                kind: settings.kind.clone(),
                model: settings.model.clone(),
                base_url: settings.base_url.clone(),
                fallback: settings.fallback.clone(),
                local: settings.local
                    || settings.kind == ProviderKind::OpenAi && is_local_url(&settings.base_url),
                has_key: self.has_key(settings),
                is_default: settings.name == config.provider,
                price_in: settings.price_in,
                price_out: settings.price_out,
                currency: settings.currency.clone(),
            })
            .collect()
    }

    fn has_key(&self, settings: &Settings) -> bool {
        if self.0.options.demo {
            return settings.kind == ProviderKind::Demo; // never looks at real keys
        }
        settings.kind != ProviderKind::Anthropic
            || self.0.options.keys.has(&settings.name)
            || env::var(CLAUDE_KEY_VAR).is_ok_and(|key| !key.is_empty())
    }
}
