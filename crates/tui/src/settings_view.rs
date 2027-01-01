//! How the settings look.

use hansei_config::{ProviderKind, Style};
use hansei_service::{FolderView, ProviderView, SettingsView};
use ratatui::text::{Line, Span};

use crate::layout::{Lines, column, trunc};
use crate::model::Model;
use crate::settings::{Row, rows};
use crate::theme::Paint;

const NAME: usize = 32;
const KIND: usize = 14;
const SUBJECT: usize = 22;
const PROVIDER: usize = 12;
/// Folders of the vault's path that are shown.
const VAULT_PARTS: usize = 2;
const STYLES: [(Style, &str); 3] = [
    (Style::System, "style.system"),
    (Style::KanteLight, "style.kante-light"),
    (Style::Kante, "style.kante"),
];

type Spans = Vec<Span<'static>>;

impl Model {
    pub fn view_settings(&mut self) -> Lines {
        let Some(settings) = &self.settings else {
            return vec![self.st.dim.paint("…").into()];
        };
        let rows = rows(settings);
        self.settings_row = self.settings_row.min(rows.len() - 1);

        let mut lines = vec![self.folder_head(settings)];
        let mut selected = 0;
        for (at, row) in rows.iter().enumerate() {
            lines.extend(self.section_head(row, at.checked_sub(1).map(|at| &rows[at])));
            if at == self.settings_row {
                selected = lines.len();
            }
            let mark = if at == self.settings_row {
                "▌ "
            } else {
                "  "
            };
            let mut line = vec![self.st.key.paint(mark)];
            line.extend(self.row_line(row, settings));
            lines.push(line.into());
            if let Row::Provider(at) = row {
                lines.extend(self.address_line(&settings.providers[*at]));
            }
        }
        lines.extend(self.style_lines(settings));

        // The selected row stays in view.
        let first = (selected + 1).saturating_sub(self.body_height());
        lines.split_off(first)
    }

    fn folder_head(&self, settings: &SettingsView) -> Line<'static> {
        let parts: Vec<&str> = settings.vault.split('/').collect();
        let vault = if parts.len() > VAULT_PARTS + 1 {
            format!("…/{}", parts[parts.len() - VAULT_PARTS..].join("/"))
        } else {
            settings.vault.clone()
        };
        let head = format!("{}  {vault}", self.caps("folders"));
        self.st.dim.paint(head).into()
    }

    /// The title before the first row of a group.
    fn section_head(&self, row: &Row, before: Option<&Row>) -> Lines {
        let title = |key: &str| vec!["".into(), self.st.dim.paint(self.caps(key)).into()];
        let is_check = |row: &Row| matches!(row, Row::Codename(_) | Row::Required(_) | Row::Days);
        match row {
            Row::Update => vec!["".into()],
            Row::Provider(0) => title("providers"),
            row if is_check(row) && !before.is_some_and(is_check) => title("checks"),
            _ => Lines::new(),
        }
    }

    fn row_line(&self, row: &Row, settings: &SettingsView) -> Spans {
        let st = &self.st;
        let text = |text: String| vec![st.base.paint(text)];
        match row {
            Row::Folder(at) => self.folder_line(&settings.folders[*at], settings),
            Row::Provider(at) => self.provider_line(&settings.providers[*at]),
            Row::Codename(from) => {
                let kind = column(&self.t("codenames", &[]), KIND);
                let mut line = text(format!("{kind} {} → ", column(from, SUBJECT)));
                line.push(match settings.codenames.get(from) {
                    Some(to) if !to.is_empty() => st.base.paint(to.clone()),
                    _ => st.dim.paint(self.t("onlyReport", &[])),
                });
                line
            }
            Row::Required(folder) => {
                let kind = column(&self.t("required", &[]), KIND);
                let fields = settings.required.get(folder).map(|f| f.join(", "));
                let folder = column(&format!("{folder}/"), SUBJECT);
                text(format!("{kind} {folder}   {}", fields.unwrap_or_default()))
            }
            Row::Days if settings.review_days <= 0 => text(self.t("reviewOff", &[])),
            Row::Days => text(self.t("reviewDays", &[&settings.review_days])),
            Row::Limit if settings.month_limit <= 0.0 => text(self.t("noMonthLimit", &[])),
            Row::Limit => text(self.t("monthLimit", &[&settings.month_limit])),
            Row::Update if settings.update_check => text(self.t("updateOn", &[])),
            Row::Update => text(self.t("updateOff", &[])),
        }
    }

    fn folder_line(&self, folder: &FolderView, settings: &SettingsView) -> Spans {
        let st = &self.st;
        let name = format!("{}{}/", "  ".repeat(folder.depth), folder.name);
        let mut line = vec![st.base.paint(format!("{} ", column(&name, NAME)))];
        line.push(if folder.blocked {
            st.fail.paint(format!("■ {}", self.t("blocked", &[])))
        } else if folder.allowed {
            st.ok.paint(format!("✓ {}", self.t("allowed", &[])))
        } else {
            st.dim.paint("·")
        });
        if folder.local_only {
            line.push(st.warn.paint(format!(" · {}", self.t("localOnly", &[]))));
        }

        // The rulebook only where the folder is allowed on its own.
        if settings.allow.contains(&folder.path) && !folder.rulebook.is_empty() {
            let mut files: Vec<&str> = Vec::new();
            for file in &folder.rulebook {
                if !files.contains(&file.as_str()) {
                    files.push(file);
                }
            }
            let files = format!("  {}: {}", self.t("rulebook", &[]), files.join(", "));
            line.push(st.dim.paint(files));
        }
        line
    }

    fn provider_line(&self, provider: &ProviderView) -> Spans {
        let st = &self.st;
        let name = column(&provider.name, PROVIDER);
        let model = column(&provider.model, SUBJECT);
        let mut line = vec![st.base.paint(format!("{name} {model} "))];
        let needs_key = !provider.local && provider.kind != ProviderKind::Demo;
        if provider.has_key {
            line.push(st.ok.paint(self.t("hasKey", &[]) + "  "));
        } else if needs_key {
            line.push(st.fail.paint(self.t("noKey", &[]) + "  "));
        }
        if provider.is_default {
            line.push(st.key.paint(self.t("default", &[]) + "  "));
        }
        if provider.local {
            line.push(st.warn.paint(self.t("localOnly", &[]) + "  "));
        }
        let has_price = provider.price_in > 0.0 || provider.price_out > 0.0;
        line.push(st.dim.paint(if has_price {
            self.t("price", &[&provider.price_in, &provider.price_out])
        } else {
            self.t("noPrice", &[])
        }));
        line
    }

    fn address_line(&self, provider: &ProviderView) -> Option<Line<'static>> {
        if provider.base_url.is_empty() {
            return None;
        }
        let url = trunc(&provider.base_url, self.width.saturating_sub(4));
        Some(self.st.dim.paint(format!("    {url}")).into())
    }

    fn style_lines(&self, settings: &SettingsView) -> Lines {
        let st = &self.st;
        let mut choice = vec![st.dim.paint(format!("{}  ", self.caps("style")))];
        for (style, key) in STYLES {
            let is_chosen = style == settings.style;
            let tone = if is_chosen { st.bar } else { st.dim };
            choice.push(tone.paint(format!(" {} ", self.t(key, &[]))));
        }
        vec![
            "".into(),
            choice.into(),
            st.dim.paint(self.t("styleNote", &[])).into(),
            "".into(),
            st.dim.paint(trunc(&settings.path, self.width)).into(),
        ]
    }
}
