//! Settings like the app's window: folders, checks, providers, limit and style.

use hansei_config::Style;
use hansei_service::{ProviderView, SettingsPatch, SettingsView};

use crate::model::{Commands, Input, Model, Msg, down, load};

/// Days per +/- on the age of the review date.
const REVIEW_STEP: i64 = 30;

/// One selectable line.
#[derive(Clone)]
pub enum Row {
    Folder(usize),
    Codename(String),
    Required(String),
    Days,
    Provider(usize),
    Limit,
    Update,
}

/// The value the open line changes.
pub enum Editing {
    Codename(String),
    NewCodename,
    Required(String),
    Limit,
    Model(usize),
    Price(usize),
}

pub fn rows(settings: &SettingsView) -> Vec<Row> {
    let mut rows: Vec<Row> = (0..settings.folders.len()).map(Row::Folder).collect();
    rows.extend(settings.codenames.keys().cloned().map(Row::Codename));
    rows.extend(settings.required.keys().cloned().map(Row::Required));
    rows.push(Row::Days);
    rows.extend((0..settings.providers.len()).map(Row::Provider));
    rows.push(Row::Limit);
    if settings.update_offered {
        rows.push(Row::Update);
    }
    rows
}

impl Model {
    pub fn on_settings_key(&mut self, key: &str) -> Commands {
        let Some(settings) = self.settings.clone() else {
            return Vec::new();
        };
        let rows = rows(&settings);
        match key {
            "j" | "down" => self.settings_row = down(self.settings_row, rows.len()),
            "k" | "up" => self.settings_row = self.settings_row.saturating_sub(1),
            "t" => {
                return patch(SettingsPatch {
                    style: Some(next_style(settings.style)),
                    ..SettingsPatch::default()
                });
            }
            "a" => self.edit(Editing::NewCodename, ""),
            _ => {
                let row = rows.get(self.settings_row).cloned();
                return row.map_or_else(Vec::new, |row| self.on_row_key(key, row, settings));
            }
        }
        Vec::new()
    }

    fn on_row_key(&mut self, key: &str, row: Row, settings: SettingsView) -> Commands {
        let mut change = SettingsPatch::default();
        match (row, key) {
            (Row::Folder(at), _) => return on_folder_key(key, at, settings),
            (Row::Provider(at), _) => return self.on_provider_key(key, at, &settings),
            (Row::Codename(name), "enter") => {
                let to = settings.codenames.get(&name).cloned().unwrap_or_default();
                self.edit(Editing::Codename(name), &to);
                return Vec::new();
            }
            (Row::Codename(name), "x") => {
                let mut names = settings.codenames;
                names.remove(&name);
                change.codenames = Some(names);
            }
            (Row::Required(folder), "enter") => {
                let fields = settings.required.get(&folder).map(|f| f.join(", "));
                self.edit(Editing::Required(folder), &fields.unwrap_or_default());
                return Vec::new();
            }
            (Row::Required(folder), "x") => {
                let mut required = settings.required;
                required.remove(&folder);
                change.required = Some(required);
            }
            // In steps, e.g. "+": 180 → 210 days.
            (Row::Days, "+" | "l" | "right") => {
                change.review_days = Some(settings.review_days + REVIEW_STEP);
            }
            (Row::Days, "-" | "h" | "left") => {
                change.review_days = Some((settings.review_days - REVIEW_STEP).max(0));
            }
            (Row::Limit, "enter") => {
                self.edit(Editing::Limit, &settings.month_limit.to_string());
                return Vec::new();
            }
            (Row::Update, "enter" | " ") => change.update_check = Some(!settings.update_check),
            _ => return Vec::new(),
        }
        patch(change)
    }

    fn on_provider_key(&mut self, key: &str, at: usize, settings: &SettingsView) -> Commands {
        let Some(provider) = settings.providers.get(at) else {
            return Vec::new();
        };
        let name = provider.name.clone();
        match key {
            "enter" => {
                return patch(SettingsPatch {
                    provider: Some(name),
                    ..SettingsPatch::default()
                });
            }
            "K" => {
                self.key_for = name;
                self.open_input(Input::Key);
            }
            "M" => self.edit(Editing::Model(at), &provider.model),
            "P" => {
                let prices = format!("{} {}", provider.price_in, provider.price_out);
                self.edit(Editing::Price(at), &prices);
            }
            "c" => {
                self.show_toast(self.t("testing", &[]));
                return self.check_provider(name);
            }
            _ => {}
        }
        Vec::new()
    }

    fn check_provider(&self, name: String) -> Commands {
        let lang = self.lang.clone();
        vec![Box::new(move |api| {
            let check = api.check_provider(&name);
            if !check.ok {
                return Msg::Failed(format!("{name}: {}", check.message));
            }
            let models = check.models.len();
            Msg::Toast(crate::text::text(&lang, "providerOK", &[&name, &models]))
        })]
    }

    /// Opens the line for a value.
    fn edit(&mut self, what: Editing, value: &str) {
        self.editing = Some(what);
        self.open_input(Input::Setting);
        self.line.set(value);
    }

    pub fn setting_prompt(&self) -> String {
        let providers = self.settings.iter().flat_map(|s| &s.providers);
        let name = |at: &usize| {
            let provider = providers.clone().nth(*at);
            provider.map(|p| p.name.clone()).unwrap_or_default()
        };
        match &self.editing {
            Some(Editing::Codename(from)) => self.t("prompt.codename", &[from]),
            Some(Editing::NewCodename) => self.t("prompt.newCodename", &[]),
            Some(Editing::Required(folder)) => format!("{} {folder}", self.t("required", &[])),
            Some(Editing::Limit) => self.t("prompt.limit", &[]),
            Some(Editing::Model(at)) => self.t("prompt.model", &[&name(at)]),
            Some(Editing::Price(at)) => self.t("prompt.price", &[&name(at)]),
            None => String::new(),
        }
    }

    /// Saves what the line collected; what makes no sense changes nothing.
    pub fn submit_setting(&mut self, text: &str) -> Commands {
        let (Some(what), Some(settings)) = (self.editing.take(), self.settings.clone()) else {
            return Vec::new();
        };
        changed(what, text, settings).map_or_else(Vec::new, patch)
    }
}

fn changed(what: Editing, text: &str, settings: SettingsView) -> Option<SettingsPatch> {
    let mut change = SettingsPatch::default();
    let mut names = settings.codenames;
    match what {
        Editing::Codename(from) => {
            names.insert(from, text.to_owned());
            change.codenames = Some(names);
        }
        Editing::NewCodename => {
            let (from, to) = text.split_once('=')?;
            let from = Some(from.trim()).filter(|from| !from.is_empty())?;
            names.insert(from.to_owned(), to.trim().to_owned());
            change.codenames = Some(names);
        }
        Editing::Required(folder) => {
            let fields = text.split(',').map(str::trim).filter(|f| !f.is_empty());
            let fields = fields.map(str::to_owned).collect();
            let mut required = settings.required;
            required.insert(folder, fields);
            change.required = Some(required);
        }
        Editing::Limit => change.month_limit = Some(number(text)?),
        Editing::Model(at) => {
            let mut providers = settings.providers;
            text.clone_into(&mut providers.get_mut(at)?.model);
            change.providers = Some(providers);
        }
        Editing::Price(at) => {
            let mut providers = settings.providers;
            set_prices(providers.get_mut(at)?, text)?;
            change.providers = Some(providers);
        }
    }
    Some(change)
}

/// Reads "3 15": the price of a million tokens in and out.
fn set_prices(provider: &mut ProviderView, text: &str) -> Option<()> {
    let (input, output) = text.split_once(char::is_whitespace)?;
    provider.price_in = number(input)?;
    provider.price_out = number(output.trim())?;
    Some(())
}

/// A number; a comma is fine, too.
fn number(text: &str) -> Option<f64> {
    text.replace(',', ".").parse().ok()
}

fn on_folder_key(key: &str, at: usize, settings: SettingsView) -> Commands {
    let Some(path) = settings.folders.get(at).map(|f| f.path.clone()) else {
        return Vec::new();
    };
    let mut change = SettingsPatch::default();
    match key {
        " " => change.allow = Some(toggled(settings.allow, path)),
        "b" => change.block = Some(toggled(settings.block, path)),
        "l" => change.local_only = Some(toggled(settings.local_only, path)),
        _ => return Vec::new(),
    }
    patch(change)
}

/// The list with the item, or without it if it was there.
fn toggled(mut list: Vec<String>, item: String) -> Vec<String> {
    let count = list.len();
    list.retain(|other| *other != item);
    if list.len() == count {
        list.push(item);
    }
    list
}

fn patch(change: SettingsPatch) -> Commands {
    load(
        move |api| api.set_settings(change),
        |view| Msg::Settings(Box::new(view)),
    )
}

fn next_style(style: Style) -> Style {
    match style {
        Style::System => Style::KanteLight,
        Style::KanteLight => Style::Kante,
        Style::Kante => Style::System,
    }
}
