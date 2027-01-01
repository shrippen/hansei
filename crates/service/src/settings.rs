//! The settings page: reading, changing, keys and the check of a provider.

use std::time::Duration;

use hansei_config::{
    ANDON_HOOK_KEY, ANDON_KEY, Config, Error as ConfigError, Provider as Settings, is_andon_name,
    is_web_url,
};
use hansei_llm::{Cancel, NoTools, Request, Usage};
use hansei_redact::mask;

use crate::feedback::base_name;
use crate::service::locked;
use crate::{
    Error, Event, EventKind, FolderView, Freshness, ProviderCheck, ProviderView, Result,
    RuleSectionView, Service, SettingsPatch, SettingsView,
};

const FOLDER_DEPTH: usize = 3;
const CHECK_TIMEOUT: Duration = Duration::from_secs(90);
/// Between note and section of a reference, e.g. "Design.md › Secrets".
const REFERENCE: char = '›';

impl Service {
    /// The editable settings with the folders of the vault.
    pub(crate) fn settings_view(&self) -> SettingsView {
        let config = self.config();
        SettingsView {
            vault: config.vault.clone(),
            folders: self.folder_tree(&config),
            allow: config.allow.clone(),
            block: config.block.clone(),
            local_only: config.local_only.clone(),
            provider: config.provider.clone(),
            providers: self.provider_views(),
            style: config.style,
            max_batch_files: config.max_batch_files,
            review_days: config.checks.review_days,
            month_limit: config.month_limit,
            update_check: !config.no_update_check,
            update_offered: self.is_update_offered(),
            review_field: config.checks.review_field.clone(),
            codenames: config.checks.codenames.clone(),
            required: config.checks.required.clone(),
            rulebooks: config.rulebooks.clone(),
            default_rules: config.default_rules.clone(),
            path: config.path().to_string_lossy().into_owned(),
        }
    }

    /// The folders of the vault with the rulebooks that apply to each.
    fn folder_tree(&self, config: &Config) -> Vec<FolderView> {
        let folders = self.0.vault.folders(FOLDER_DEPTH).into_iter();
        folders
            .map(|folder| FolderView {
                name: base_name(&folder.path).to_owned(),
                depth: folder.path.matches('/').count(),
                allowed: folder.allowed,
                blocked: folder.blocked,
                local_only: folder.local_only,
                rulebook: if folder.allowed {
                    config.rulebook_files(&folder.path).to_vec()
                } else {
                    Vec::new()
                },
                path: folder.path,
            })
            .collect()
    }

    /// Reads the settings file again, so that values no front end can change survive. Before
    /// the first save there is no file: then a copy of the running settings. A file that
    /// cannot be read is an error, or saving would overwrite it.
    fn stored_config(&self) -> Result<Config> {
        let running = self.config();
        match Config::read(running.path()) {
            Err(ConfigError::NotFound(_)) => Ok(Config::clone(&running)),
            // An invalid value may be what the patch repairs; it is validated after it.
            stored => Ok(stored?),
        }
    }

    /// Changes and saves settings. Blocking always wins over allowing.
    pub(crate) fn change_settings(&self, patch: SettingsPatch) -> Result<SettingsView> {
        let mut config = self.stored_config()?;
        patch.apply(&mut config);
        config.validate()?;
        let is_incomplete = |p: &Settings| p.name.is_empty() || p.model.is_empty();
        if config.providers.iter().any(is_incomplete) {
            return Err(Error::text("provider needs a name and a model"));
        }
        config.save()?;

        // Loading normalises the lists.
        let fresh = Config::load(config.path())?;
        self.0.vault.set_scope(&fresh);
        self.replace_config(fresh);
        locked(&self.0.providers).clear();
        self.rescan(Freshness::Fresh);
        self.publish(&Event::new(EventKind::Settings));
        Ok(self.settings_view())
    }

    /// Sends a tiny request to a provider and lists its models, so a wrong key or a stopped
    /// Ollama shows up in the settings rather than on the first task.
    pub(crate) fn try_provider(&self, name: &str) -> ProviderCheck {
        let mut check = ProviderCheck::default();
        let provider = match self.provider(name) {
            Ok(provider) => provider,
            Err(error) => {
                check.message = error.to_string();
                return check;
            }
        };
        let cancel = Cancel::after(CHECK_TIMEOUT);
        if let Some(Ok(models)) = provider.models(&cancel) {
            check.models = models;
        }
        let request = Request {
            system: "Answer with the single word OK.",
            prompt: "OK?",
            tools: &mut NoTools,
            max_turns: 1,
            on_event: &|_| {},
        };
        match provider.run(&cancel, request, &mut Usage::default()) {
            Ok(text) => {
                check.ok = true;
                text.trim().clone_into(&mut check.message);
            }
            Err(error) => check.message = error.to_string(),
        }
        check
    }

    /// Finds a section of a rulebook note, e.g. "Design.md › Secrets" or "IT/Design.md".
    pub(crate) fn find_section(&self, reference: &str) -> Result<RuleSectionView> {
        let (file, section) = reference.split_once(REFERENCE).unwrap_or((reference, ""));
        let (file, section) = (file.trim(), section.trim());
        let is_meant = |path: &str| {
            let base = base_name(path);
            path == file || base == file || base.strip_suffix(".md") == Some(file)
        };
        let config = self.config();
        let Some(path) = config.rule_files().into_iter().find(|path| is_meant(path)) else {
            return Err(Error::Text(format!("no rulebook note matches {file:?}")));
        };
        let text = self.0.vault.read_rule(path)?;
        let (heading, body) = section_of(&text, section);
        Ok(RuleSectionView {
            file: path.to_owned(),
            heading,
            text: mask(&body),
        })
    }

    /// Stores the key of a provider or of Andon in the keyring.
    pub(crate) fn store_key(&self, provider: &str, key: &str) -> Result<()> {
        let key = key.trim();
        if provider == ANDON_HOOK_KEY && !key.is_empty() && !is_web_url(key) {
            return Err(self.error("andonHookForm", &[]));
        }
        if self.config().provider_by_name(provider).is_none() && !is_andon_name(provider) {
            return Err(Error::Text(format!(
                "provider {provider:?} is not configured"
            )));
        }
        self.0.options.keys.set(provider, key)?;
        locked(&self.0.providers).remove(provider);
        if provider == ANDON_KEY {
            locked(&self.0.docs).view.checked = None; // ask again at once
        }
        self.publish(&Event::new(EventKind::Settings));
        if provider == ANDON_HOOK_KEY {
            self.0.sender.note_change();
            self.wake_andon();
        }
        Ok(())
    }
}

impl SettingsPatch {
    /// Sets what the patch names; everything else stays.
    fn apply(self, config: &mut Config) {
        set(&mut config.allow, self.allow);
        set(&mut config.block, self.block);
        set(&mut config.local_only, self.local_only);
        set(&mut config.provider, self.provider);
        set(&mut config.checks.codenames, self.codenames);
        set(&mut config.checks.required, self.required);
        set(&mut config.checks.review_days, self.review_days);
        set(&mut config.month_limit, self.month_limit);
        set(&mut config.no_update_check, self.update_check.map(|on| !on));
        set(&mut config.rulebooks, self.rulebooks);
        set(&mut config.style, self.style);
        let providers = self
            .providers
            .map(|list| list.into_iter().map(stored).collect());
        set(&mut config.providers, providers);
    }
}

fn set<T>(to: &mut T, from: Option<T>) {
    if let Some(value) = from {
        *to = value;
    }
}

/// A provider as the settings file keeps it.
fn stored(view: ProviderView) -> Settings {
    Settings {
        name: view.name.trim().to_owned(),
        kind: view.kind,
        model: view.model,
        base_url: view.base_url,
        fallback: view.fallback,
        local: view.local,
        price_in: view.price_in,
        price_out: view.price_out,
        currency: view.currency,
    }
}

/// The heading and text of the first section whose heading contains `name` (the whole note
/// when it is empty or not found).
fn section_of(text: &str, name: &str) -> (String, String) {
    let whole = || (String::new(), text.to_owned());
    if name.is_empty() {
        return whole();
    }
    let wanted = name.to_lowercase();
    let lines: Vec<&str> = text.split('\n').map(str::trim).collect();
    let is_heading = |line: &&str| level(line) > 0 && line.to_lowercase().contains(&wanted);
    let Some(start) = lines.iter().position(is_heading) else {
        return whole();
    };
    let depth = level(lines[start]);
    let is_next = |line: &str| {
        let own = level(line);
        own > 0 && own <= depth && line[own..].starts_with(' ')
    };
    let body: Vec<&str> = text
        .split('\n')
        .skip(start + 1)
        .take_while(|line| !is_next(line.trim()))
        .collect();
    let heading = lines[start].trim_start_matches(['#', ' ']).trim();
    (heading.to_owned(), body.join("\n").trim().to_owned())
}

/// The level of a Markdown heading, 0 for other lines.
fn level(line: &str) -> usize {
    line.len() - line.trim_start_matches('#').len()
}
