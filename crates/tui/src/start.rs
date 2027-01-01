//! The start screen: conformity, waiting batches, costs and the findings of the checks.

use hansei_batch::Column;
use hansei_service::HomeView;
use hansei_stats::MonthCost;
use jiff::Timestamp;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::layout::{Lines, beside, boxed, cells, column, joined, line_cells, trunc, wrap};
use crate::model::{Commands, Model, Msg, down, load};
use crate::review_view::{base_name, minutes_between};
use crate::theme::Paint;

const FINDINGS_SHOWN: usize = 8;
const WAITING_SHOWN: usize = 3;
const HOUR: i64 = 60;
const DAY: i64 = 24 * HOUR;
const SPARKS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
const PERCENT: f64 = 100.0;
/// Columns from which the page spells out its actions.
const WIDE: usize = 120;
const MIN_TILE: usize = 24;
/// Lines below the figure of a tile.
const TILE_LINES: usize = 2;
const TITLE: usize = 32;
const TOPIC: usize = 12;
const BAR: std::ops::RangeInclusive<usize> = 8..=20;

impl Model {
    pub fn on_start_key(&mut self, key: &str) -> Commands {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        match key {
            "j" | "down" => self.row = down(self.row, home.findings.len()),
            "k" | "up" => self.row = self.row.saturating_sub(1),
            "u" => {
                let Some(version) = home.update.as_ref().map(|u| u.version.clone()) else {
                    return Vec::new();
                };
                return load(
                    move |api| {
                        api.dismiss_update(&version)?;
                        api.home()
                    },
                    |home| Msg::Home(Box::new(home)),
                );
            }
            " " | "l" | "right" | "enter" | "b" => {
                let Some(found) = home.findings.get(self.row) else {
                    return Vec::new();
                };
                let rule = found.rule.clone();
                if !matches!(key, "enter" | "b") {
                    return self.toggle_findings(rule);
                }
                // A batch from this check is still open: go there, do not make a second one.
                return match home.open.get(&rule).cloned() {
                    Some(id) => self.open(id, String::new()),
                    None => Self::batch_from(&rule),
                };
            }
            _ => {}
        }
        Vec::new()
    }

    /// Shows the findings of a check below its row, or hides them.
    fn toggle_findings(&mut self, rule: String) -> Commands {
        if self.expanded == rule {
            self.expanded.clear();
            return Vec::new();
        }
        self.expanded = rule;
        Self::load_findings()
    }

    /// Makes a batch from the findings of a check and opens it.
    pub fn batch_from(rule: &str) -> Commands {
        let rule = rule.to_owned();
        load(
            move |api| api.finding_batch(&rule, ""),
            |batch| Msg::Open {
                batch: batch.id,
                path: String::new(),
            },
        )
    }

    pub fn view_start(&self) -> Lines {
        let Some(home) = &self.home else {
            return vec![self.st.dim.paint("…").into()];
        };
        let mut lines = self.tiles(home);
        lines.push("".into());
        let sections = [
            ("waiting", "  Tab", self.waiting_lines()),
            ("aiCosts", "", self.cost_lines(home)),
        ];
        for (key, hint, section) in sections {
            if !section.is_empty() {
                lines.push(self.st.dim.paint(self.caps(key) + hint).into());
                lines.extend(section);
                lines.push("".into());
            }
        }
        lines.push(self.st.dim.paint(self.caps("findings")).into());
        lines.extend(self.rule_lines(home));
        lines.extend(self.foot_lines(home));
        lines
    }

    fn tiles(&self, home: &HomeView) -> Lines {
        let stats = &home.stats;
        let width = (self.width.saturating_sub(4) / 3).max(MIN_TILE);
        let change = (stats.conformity - stats.week_ago) * PERCENT;
        let change = if stats.has_week_ago {
            self.t("thisWeek", &[&format!("{:+}", round(change))])
        } else {
            String::new()
        };
        let conformity = format!("{} %", round(stats.conformity * PERCENT));
        let waiting = self.n("waitingN", home.waiting, &[&home.waiting_hunks]);
        let streak = self.n("streakN", stats.streak as usize, &[]);
        let today = self.t("today", &[&stats.reviewed_today]);
        let gap = || vec![Line::from(" "); TILE_LINES + 4];
        beside(vec![
            self.tile(
                "conformity",
                conformity,
                &change,
                self.spark(&stats.spark),
                width,
            ),
            gap(),
            self.tile(
                "waiting",
                home.waiting.to_string(),
                &waiting,
                "".into(),
                width,
            ),
            gap(),
            self.tile(
                "streak",
                stats.streak.to_string(),
                &joined(&[streak, today], " · "),
                "".into(),
                width,
            ),
        ])
    }

    /// A figure with a label; the text below wraps to two lines instead of being cut.
    fn tile(
        &self,
        label: &str,
        figure: String,
        below: &str,
        spark: Span<'static>,
        width: usize,
    ) -> Lines {
        let st = &self.st;
        let inner = width.saturating_sub(4);
        let mut text = wrap(below, inner);
        if text.len() > TILE_LINES {
            let rest = text.split_off(TILE_LINES - 1).join(" ");
            text.push(trunc(&rest, inner));
        }
        let mut lines: Lines = vec![
            st.dim.paint(self.caps(label)).into(),
            st.strong.paint(figure).into(),
        ];
        lines.extend(text.into_iter().map(|line| st.dim.paint(line).into()));
        if !spark.content.is_empty() {
            match lines.last_mut() {
                Some(last)
                    if !below.is_empty()
                        && line_cells(last) + 2 + cells(&spark.content) <= inner =>
                {
                    last.spans.extend(["  ".into(), spark]);
                }
                _ => lines.push(spark.into()),
            }
        }
        lines.resize(TILE_LINES + 2, "".into());
        boxed(lines, width, st.border)
    }

    fn rule_lines(&self, home: &HomeView) -> Lines {
        let st = &self.st;
        if home.findings.is_empty() {
            return vec![st.ok.paint(self.t("noFindings", &[])).into()];
        }
        let most = home.findings.iter().map(|f| f.count).max().unwrap_or(0);
        let width = (self.width / 6).clamp(*BAR.start(), *BAR.end());
        let mut lines = Lines::new();
        for (at, found) in home.findings.iter().enumerate() {
            let is_open = self.expanded == found.rule;
            let arrow = if is_open { "▾" } else { "▸" };
            let title = home.titles.get(&found.rule).map_or("", String::as_str);
            let title = format!("{arrow} {} ", column(title, TITLE));
            let full = (found.count * width / most.max(1)).max(1);
            let count = self.count_text(found.count, found.paths.len());

            let is_selected = at == self.row;
            let (mark, tone) = if is_selected {
                ("▌ ", st.strong)
            } else {
                ("  ", st.base)
            };
            let mut row = vec![
                st.key.paint(mark),
                tone.paint(title),
                self.rule_style(&found.rule).paint("█".repeat(full)),
                st.border.paint("░".repeat(width - full)),
                st.dim.paint(format!("  {count}")),
            ];
            if is_selected {
                row.extend(self.rule_hint(home.open.contains_key(&found.rule)));
            }
            lines.push(row.into());
            if is_open {
                lines.extend(self.finding_lines(&found.rule));
            }
        }
        lines
    }

    fn rule_hint(&self, has_batch: bool) -> Vec<Span<'static>> {
        if self.width < WIDE {
            return vec![self.st.key.paint("  ⏎")];
        }
        let action = if has_batch {
            "openBatch"
        } else {
            "createBatch"
        };
        let action = format!("  ⏎ {}", self.t(action, &[]));
        let details = format!("  ␣ {}", self.t("details", &[]));
        vec![self.st.key.paint(action), self.st.dim.paint(details)]
    }

    fn foot_lines(&self, home: &HomeView) -> Lines {
        let st = &self.st;
        let mut lines = Lines::new();
        let error = home.andon.as_ref().map_or("", |andon| andon.error.as_str());
        if !error.is_empty() {
            lines.extend(["".into(), st.warn.paint(trunc(error, self.width)).into()]);
        }
        if let Some(status) = &self.status {
            let foot = [
                status.vault_name.clone(),
                status.allowed.join(", "),
                self.n("notes", status.notes, &[]),
                self.t("checked", &[&self.ago(home.checked)]),
            ];
            let foot = trunc(&joined(&foot, " · "), self.width);
            lines.extend(["".into(), st.dim.paint(foot).into()]);
        }
        lines
    }

    /// "3 Befunde" or "3 Befunde in 2 Notizen", like the app.
    pub fn count_text(&self, findings: usize, notes: usize) -> String {
        let count = self.n("findingsN", findings, &[]);
        if findings == notes || notes == 0 {
            return count; // no notes: stacks without one
        }
        self.t("inNotes", &[&count, &self.n("notes", notes, &[])])
    }

    /// Colours a check by how urgent it is, like the app.
    fn rule_style(&self, rule: &str) -> Style {
        let id = serde_json::from_value(rule.into());
        match id {
            Ok(hansei_rules::Id::Secret) => self.st.fail,
            Ok(hansei_rules::Id::Codename | hansei_rules::Id::Frontmatter) => self.st.hl,
            Ok(hansei_rules::Id::Review) => self.st.info,
            _ => self.st.warn,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a share between 0 and 1 picks one of eight"
    )]
    fn spark(&self, shares: &[f64]) -> Span<'static> {
        let last = SPARKS.len() - 1;
        let bar = |share: &f64| SPARKS[((share * last as f64) as usize).min(last)];
        self.st.ok.paint(shares.iter().map(bar).collect::<String>())
    }

    /// This month's AI costs, a line per currency: the sum, the limit and a bar per day, e.g.
    /// "3.20 EUR of 10.00 EUR   1. ▁▁▅ 3.  per day, …".
    fn cost_lines(&self, home: &HomeView) -> Lines {
        let line = |cost: &MonthCost| self.cost_line(cost, home.month_limit);
        home.costs.iter().map(line).collect()
    }

    fn cost_line(&self, cost: &MonthCost, limit: f64) -> Line<'static> {
        let st = &self.st;
        let money = |value: f64| format!("{value:.2} {}", cost.currency);
        let sum = if limit > 0.0 {
            self.t("costOf", &[&money(cost.sum), &money(limit)])
        } else {
            money(cost.sum)
        };
        let mut line = vec![st.strong.paint(format!("  {sum}"))];
        if limit > 0.0 && cost.sum >= limit {
            line.push(st.fail.paint(format!("  {}", self.t("limitReached", &[]))));
        }
        let peak = cost.days.iter().copied().fold(0.0, f64::max);
        if peak > 0.0 {
            let shares: Vec<f64> = cost.days.iter().map(|day| day / peak).collect();
            let most = self.t("costPeak", &[&money(peak)]);
            line.push(st.dim.paint("   1. "));
            line.push(self.spark(&shares));
            line.push(st.dim.paint(format!(" {}.  {most}", cost.days.len())));
        }
        line.into()
    }

    /// The findings of one check, below its row.
    fn finding_lines(&self, rule: &str) -> Lines {
        let st = &self.st;
        let Some(view) = &self.findings else {
            return vec![st.dim.paint("    …").into()];
        };
        let found: Vec<_> = view
            .report
            .findings
            .iter()
            .filter(|f| f.rule == rule)
            .collect();
        let room = self.width.saturating_sub(40).max(10);
        let mut out = Lines::new();
        for finding in found.iter().take(FINDINGS_SHOWN) {
            let (mut place, detail) = if finding.path.is_empty() {
                (finding.detail.clone(), "")
            } else {
                let name = base_name(&finding.path).to_owned();
                (name, finding.detail.as_str())
            };
            if finding.line > 0 {
                place = format!("{place}:{}", finding.line);
            }
            let detail = joined(&[detail, &finding.excerpt], " · ");
            let place = st.strong.paint(format!("    {}  ", trunc(&place, TITLE)));
            out.push(vec![place, st.dim.paint(trunc(&detail, room))].into());
        }
        if found.len() > FINDINGS_SHOWN {
            let more = self.t("more", &[&(found.len() - FINDINGS_SHOWN)]);
            out.push(st.dim.paint(format!("    {more}")).into());
        }
        out
    }

    /// Up to three batches waiting for you.
    fn waiting_lines(&self) -> Lines {
        let st = &self.st;
        let waiting = self
            .batches
            .iter()
            .filter(|b| matches!(b.column, Column::Review | Column::Feedback));
        let room = self.width.saturating_sub(50).max(10);
        let mut lines = Lines::new();
        for batch in waiting.take(WAITING_SHOWN) {
            let counts = &batch.counts;
            let open = counts
                .hunks
                .saturating_sub(counts.accepted + counts.rejected);
            let mut line = vec![
                st.tag.paint(format!("  {} ", trunc(&batch.topic, TOPIC))),
                st.strong.paint(trunc(&batch.title, room)),
                st.dim.paint(format!(" · {}", self.t("openN", &[&open]))),
            ];
            if batch.questions > 0 {
                let questions = self.n("questions", batch.questions, &[]);
                line.push(st.warn.paint(format!(" {questions}")));
            }
            lines.push(line.into());
        }
        lines
    }

    /// How long ago something was, e.g. "vor 5 min".
    pub fn ago(&self, time: Timestamp) -> String {
        match minutes_between(time, Timestamp::now()) {
            minutes @ ..HOUR => self.t("agoMin", &[&minutes.max(1)]),
            minutes @ ..DAY => self.t("agoHour", &[&(minutes / HOUR)]),
            minutes => self.t("agoDay", &[&(minutes / DAY)]),
        }
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a percentage is small")]
fn round(value: f64) -> i64 {
    value.round() as i64
}
