//! How the review screen looks: batches on the left, the diff in the middle, the thread on
//! the right. Narrow terminals leave out the thread, then the batches.

use hansei_batch::{Author, Counts, FileStatus, Status, Usage};
use hansei_diff::Mode;
use hansei_service::{BatchSummary, BatchView, DecideResult, FileState, FileSummary, FileView};
use jiff::Timestamp;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::layout::{Lines, beside, boxed, center, fit, joined, spread, trunc, wrap, wrapped};
use crate::model::{Hit, Model, Overlay, Target};
use crate::theme::Paint;
use crate::view::HEADER;

const LEFT: usize = 30;
const RIGHT: usize = 38;
const MIN_FOR_LEFT: usize = 96;
const MIN_FOR_RIGHT: usize = 136;
const TOPIC: usize = 12;
/// Lines of a rule shown above the diff.
const RULE_LINES: usize = 12;
/// A long error (e.g. a server's answer) must not take the place of the diff.
const ERROR_LINES: usize = 3;
const DONE_WIDTH: usize = 72;
const PERCENT: f64 = 100.0;

/// The widths of the three parts; 0: left out.
pub struct Panes {
    left: usize,
    pub center: usize,
    right: usize,
}

impl Model {
    pub fn panes(&self) -> Panes {
        let shown = |width, min| if self.width >= min { width } else { 0 };
        let (left, right) = (shown(LEFT, MIN_FOR_LEFT), shown(RIGHT, MIN_FOR_RIGHT));
        let taken = left + left.min(1) + right + right.min(1); // with the lines between
        Panes {
            left,
            center: self.width.saturating_sub(taken),
            right,
        }
    }

    pub fn view_review(&mut self) -> Lines {
        let height = self.body_height();
        let panes = self.panes();
        let middle = self.view_middle(panes.center, height, panes.left + panes.left.min(1));
        let rule = || vec![Line::from(self.st.border.paint("│")); height];

        let mut parts = Vec::new();
        let mut hits = Vec::new();
        if panes.left > 0 {
            let list = self.view_batches(panes.left, &mut hits);
            parts.extend([fit(list, panes.left, height), rule()]);
        }
        parts.push(fit(middle, panes.center, height));
        if panes.right > 0 {
            let thread = self.view_thread(panes.right, height);
            parts.extend([rule(), fit(thread, panes.right, height)]);
        }
        self.hits.extend(hits);
        beside(parts)
    }

    fn view_batches(&self, width: usize, hits: &mut Vec<Hit>) -> Lines {
        let st = &self.st;
        let mut lines = vec![st.dim.paint(self.caps("batches")).into()];
        let list = self.reviewable();
        if list.is_empty() {
            lines.extend(wrapped(&self.t("noBatches", &[]), width - 1, st.dim));
        }
        let mut hit = |line: usize, target: Target| {
            hits.push(Hit {
                y: HEADER + line,
                x: (0, width),
                target,
            });
        };
        for batch in list {
            let is_active = batch.id == self.batch_id;
            let counts = &batch.counts;
            let decided = counts.accepted + counts.rejected;
            let progress = [&counts.done, &counts.files, &decided, &counts.hunks];
            let progress = progress.map(|n| n as &dyn std::fmt::Display);
            let (mark, tone) = if is_active {
                (st.key.paint("▾ "), st.strong)
            } else {
                (st.base.paint("▸ "), st.muted)
            };
            hit(lines.len(), Target::Batch(batch.id.clone()));
            hit(lines.len() + 1, Target::Batch(batch.id.clone()));
            let topic = st.tag.paint(trunc(&batch.topic, TOPIC));
            let progress = format!(" {}", self.t("progressShort", &progress));
            lines.push(vec![mark, topic, st.dim.paint(progress)].into());
            lines.push(vec!["  ".into(), tone.paint(trunc(&batch.title, width - 3))].into());
            lines.push(indented(self.progress_bar(counts, width - 4)));
            if batch.revising || batch.running {
                let text = trunc(&self.working(&batch.id), width - 3);
                lines.push(vec!["  ".into(), st.warn.paint(text)].into());
            }
            let Some(view) = self.batch.as_ref().filter(|_| is_active) else {
                continue;
            };
            for file in &view.batch.files {
                hit(lines.len(), Target::File(file.path.clone()));
                lines.push(self.file_line(file, width));
            }
        }
        lines
    }

    fn file_line(&self, file: &FileSummary, width: usize) -> Line<'static> {
        let st = &self.st;
        let (icon, style) = match file.status {
            FileState::Applied => ("●", st.ok),
            FileState::Skipped | FileState::Undone => ("–", st.dim),
            FileState::Stale => ("!", st.warn),
            FileState::Open if file.feedback => ("◆", st.info),
            FileState::Open => ("○", st.dim),
        };
        let is_shown = file.path == self.path;
        let tone = if is_shown { st.selected } else { st.base };
        let name = trunc(base_name(&file.path), width - 5);
        vec![
            "  ".into(),
            style.paint(format!("{icon} ")),
            tone.paint(name),
        ]
        .into()
    }

    fn working(&self, id: &str) -> String {
        let progress = self.progress.get(id).map(String::as_str);
        self.t("working", &[&progress.unwrap_or_default()])
    }

    /// Accepted, rejected and open changes.
    pub fn progress_bar(&self, counts: &Counts, width: usize) -> Vec<Span<'static>> {
        let share = |n: usize| (n * width).checked_div(counts.hunks).unwrap_or(0);
        let (accepted, rejected) = (share(counts.accepted), share(counts.rejected));
        let rest = width.saturating_sub(accepted + rejected);
        vec![
            self.st.ok.paint("█".repeat(accepted)),
            self.st.fail.paint("█".repeat(rejected)),
            self.st.border.paint("░".repeat(rest)),
        ]
    }

    /// The file with its diff, or the batch while it has no file; `left` is where it starts.
    fn view_middle(&mut self, width: usize, height: usize, left: usize) -> Lines {
        let Some(batch) = &self.batch else {
            return wrapped(&self.t("noBatches", &[]), width, self.st.dim);
        };
        let Some(file) = &self.file else {
            return self.view_intro(batch, width);
        };
        let mut lines = self.file_head(batch, file, width);
        let drawn = self.draw_file(file, width);

        // A small window may have no room below the head.
        let room = height.saturating_sub(lines.len());
        self.scroll = self.scroll.min(drawn.lines.len().saturating_sub(room));
        let top = HEADER + lines.len();
        for (at, line) in drawn.heads.iter().enumerate() {
            let below = line.and_then(|line| line.checked_sub(self.scroll));
            if let Some(below) = below.filter(|below| *below < room) {
                self.hits.push(Hit {
                    y: top + below,
                    x: (left, left + width),
                    target: Target::Hunk(at),
                });
            }
        }
        lines.extend(drawn.lines.into_iter().skip(self.scroll).take(room));
        lines
    }

    /// Everything above the diff.
    fn file_head(&self, batch: &BatchView, file: &FileView, width: usize) -> Lines {
        let st = &self.st;
        let (folder, name) = file.path.rsplit_once('/').unwrap_or((".", &file.path));
        let title = vec![st.strong.paint(name), st.dim.paint(format!(" {folder}/"))];
        let change = if file.hunks.is_empty() {
            String::new()
        } else {
            self.t("hunk", &[&(self.hunk + 1), &file.hunks.len()])
        };
        let version = self.t("version", &[&file.current, &file.versions.len()]);
        let mode = match file.mode {
            Mode::Split => "split",
            Mode::Unified => "unified",
        };
        let info = joined(&[change.as_str(), &version, mode], " · ");
        let mut lines = vec![spread(title, st.dim.paint(info), width)];

        // A failed run or a batch that was not saved stays visible while you review.
        if !batch.batch.error.is_empty() {
            let mut text = wrap(&format!("✗ {}", batch.batch.error), width);
            if text.len() > ERROR_LINES {
                text.truncate(ERROR_LINES - 1);
                text.push("…".into());
            }
            lines.extend(text.into_iter().map(|line| st.fail.paint(line).into()));
        }
        lines.extend(self.question_lines(batch, width));
        lines.extend(self.rule_box(width));
        if file.stale {
            lines.push(st.warn.paint(format!("⚠ {}", self.t("stale", &[]))).into());
        }
        if file.status != FileStatus::Open {
            let status = self.t(&format!("file.{}", file.status.as_str()), &[]);
            lines.push(st.ok.paint(format!("● {status}")).into());
        }
        lines.extend(wrapped(&file.summary, width, st.muted));
        lines.push(st.border.paint("─".repeat(width)).into());
        lines
    }

    /// A batch without a file: what it is about, and the notes a find-only task found.
    fn view_intro(&self, view: &BatchView, width: usize) -> Lines {
        let st = &self.st;
        let batch = &view.batch;
        let mut lines = vec![st.strong.paint(batch.title.clone()).into()];
        lines.extend(wrapped(&batch.error, width, st.fail));
        if batch.running || batch.status == Status::Working {
            lines.push(st.warn.paint(self.working(&batch.id)).into());
        }
        lines.extend(wrapped(&view.summary, width, st.muted));
        lines.extend(self.question_lines(view, width));
        let half = width / 2;
        for found in batch.found.notes() {
            let path = st.strong.paint(format!("  {}  ", trunc(&found.path, half)));
            let reason = trunc(&found.reason, half.saturating_sub(4));
            lines.push(vec![path, st.dim.paint(reason)].into());
        }
        lines
    }

    /// Open questions of the AI, above the diff.
    fn question_lines(&self, batch: &BatchView, width: usize) -> Lines {
        let mut out = Lines::new();
        let open = batch.thread.iter().filter(|m| m.question && !m.answered);
        for message in open {
            let text = wrap(&message.text, width.saturating_sub(4));
            for (at, line) in text.into_iter().enumerate() {
                let mark = if at == 0 { "? " } else { "  " };
                out.push(self.st.warn.paint(format!("{mark}{line}")).into());
            }
        }
        if !out.is_empty() {
            let hint = format!("  {}", self.t("answerHint", &[]));
            out.push(self.st.dim.paint(hint).into());
        }
        out
    }

    /// The section of the rulebook behind the current change.
    fn rule_box(&self, width: usize) -> Lines {
        let Some(rule) = &self.rule else {
            return Lines::new();
        };
        let st = &self.st;
        let heading = rule.heading.trim_start_matches(['#', ' ']);
        let title = joined(&[&rule.file, heading], " › ");
        let mut body: Lines = vec![vec![st.strong.paint(title), st.dim.paint("  (Esc)")].into()];
        for line in rule.text.trim().lines() {
            body.extend(wrapped(line, width.saturating_sub(4), st.base));
        }
        if body.len() > RULE_LINES {
            body.truncate(RULE_LINES);
            body.push("…".into());
        }
        boxed(body, width, st.info)
    }

    /// What a batch used, live while it runs.
    pub fn usage_of<'a>(&'a self, batch: &'a BatchSummary) -> &'a Usage {
        let is_running = batch.running || batch.revising;
        let live = self.live.get(&batch.id).filter(|_| is_running);
        live.unwrap_or(&batch.usage)
    }

    /// Time, tokens and cost of a finished batch.
    fn done_line(&self, batch: &BatchSummary) -> String {
        let minutes = minutes_between(batch.created, batch.updated).max(1);
        let tokens = match thousands(&batch.usage) {
            0 => String::new(),
            count => self.t("cost", &[&count]),
        };
        let home = self.home.as_ref();
        let share = home.map_or(0.0, |home| home.stats.conformity * PERCENT);
        let conformity = self.t("conformityNow", &[&format!("{share:.0}")]);
        let minutes = self.t("minutes", &[&minutes]);
        joined(
            &[minutes, tokens, cost_text(&batch.usage), conformity],
            " · ",
        )
    }

    pub fn view_done(&self, done: &DecideResult) -> Lines {
        let st = &self.st;
        let batch = &done.batch;
        let counts = &batch.counts;
        let thread = self.batch.iter().flat_map(|b| &b.thread);
        let rounds = thread.filter(|m| m.role == Author::User).count();
        let files = self.n("doneFiles", counts.files, &[]);
        let rounds = self.n("rounds", rounds, &[]);
        let stats: [&dyn std::fmt::Display; 4] =
            [&files, &counts.accepted, &counts.rejected, &rounds];

        let width = DONE_WIDTH.min(self.width);
        let inner = width.saturating_sub(4);
        let mut lines = vec![
            "".into(),
            st.ok
                .paint(format!("● {}", self.t("doneTitle", &[])))
                .into(),
            "".into(),
        ];
        let mut add = |text: &str, style: Style| lines.extend(wrapped(text, inner, style));
        add(&batch.title, st.strong);
        add(&self.t("doneStats2", &stats), st.base);
        add(&self.done_line(batch), st.dim);
        lines.push("".into());
        lines.extend(wrapped(&self.t("doneKeys", &[]), inner, st.dim));
        lines.push("".into());

        let card = boxed(lines, width, st.key);
        let above = self.body_height().saturating_sub(card.len()) / 2;
        let mut out = vec![Line::default(); above];
        out.extend(card.into_iter().map(|line| center(line, self.width)));
        out
    }

    pub fn view_overlay(&self, overlay: &Overlay) -> Lines {
        let mut lines = vec![
            self.st.strong.paint(overlay.title.clone()).into(),
            "".into(),
        ];
        lines.extend(self.draw_rows(&overlay.compare.rows, self.width));
        lines
    }
}

fn indented(spans: Vec<Span<'static>>) -> Line<'static> {
    let mut line = vec![Span::raw("  ")];
    line.extend(spans);
    line.into()
}

/// The file name of a path in the vault.
pub fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn minutes_between(from: Timestamp, to: Timestamp) -> i64 {
    to.duration_since(from).as_mins()
}

/// Tokens in thousands, rounded.
pub fn thousands(usage: &Usage) -> u64 {
    (usage.input + usage.output + 500) / 1000
}

/// The cost of a batch, empty without a price.
pub fn cost_text(usage: &Usage) -> String {
    if usage.cost > 0.0 {
        format!("{:.2}", usage.cost)
    } else {
        String::new()
    }
}
