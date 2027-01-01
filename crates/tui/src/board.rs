//! The board: batches and checks as cards in columns.

use hansei_batch::Column;
use hansei_service::BatchSummary;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::layout::{Lines, beside, boxed, fit, joined, trunc};
use crate::model::{Commands, Model, act, down};
use crate::review_view::cost_text;
use crate::theme::Paint;

/// Width of a column without cards.
const NARROW: usize = 6;
const MIN_COLUMN: usize = 18;
const CARD_BAR: usize = 18;

/// What a card stands for.
enum Subject {
    Rule(String),
    Batch(String),
}

struct Card {
    subject: Subject,
    topic: String,
    title: String,
    note: Option<Span<'static>>,
    meta: String,
    info: String,
    bar: Vec<Span<'static>>,
}

struct Lane {
    key: &'static str,
    style: Style,
    cards: Vec<Card>,
}

impl Model {
    pub fn on_board_key(&mut self, key: &str) -> Commands {
        let lanes = self.lanes();
        let count = |col: usize| lanes.get(col).map_or(0, |lane| lane.cards.len());
        match key {
            "h" | "left" => (self.col, self.row) = (self.col.saturating_sub(1), 0),
            "l" | "right" => (self.col, self.row) = (down(self.col, lanes.len()), 0),
            "j" | "down" => self.row = down(self.row, count(self.col)),
            "k" | "up" => self.row = self.row.saturating_sub(1),
            _ => {
                let card = lanes.get(self.col).and_then(|l| l.cards.get(self.row));
                return card.map_or_else(Vec::new, |card| self.on_card_key(key, &card.subject));
            }
        }
        Vec::new()
    }

    fn on_card_key(&mut self, key: &str, subject: &Subject) -> Commands {
        match (key, subject) {
            ("enter" | "b", Subject::Rule(rule)) => Self::batch_from(rule),
            ("enter", Subject::Batch(id)) => self.open(id.clone(), String::new()),
            ("d", Subject::Batch(id)) => {
                let id = id.clone();
                act(move |api| api.discard(&id))
            }
            ("c", Subject::Batch(id)) => {
                let id = id.clone();
                act(move |api| api.cancel(&id))
            }
            _ => Vec::new(),
        }
    }

    fn lanes(&self) -> Vec<Lane> {
        let st = &self.st;
        let lane = |key, style, cards| Lane { key, style, cards };
        let batches = |columns: &[Column]| -> Vec<Card> {
            let shown = self.batches.iter().filter(|b| columns.contains(&b.column));
            shown.map(|batch| self.batch_card(batch)).collect()
        };
        vec![
            lane("col.findings", st.tag, self.rule_cards()),
            lane(
                "col.working",
                st.warn,
                batches(&[Column::Working, Column::Failed]),
            ),
            lane("col.review", st.tag, batches(&[Column::Review])),
            lane("col.feedback", st.info, batches(&[Column::Feedback])),
            lane("col.done", st.ok, batches(&[Column::Done])),
        ]
    }

    fn rule_cards(&self) -> Vec<Card> {
        let Some(home) = &self.home else {
            return Vec::new();
        };
        let card = |found: &hansei_rules::Summary| Card {
            subject: Subject::Rule(found.rule.clone()),
            topic: String::new(),
            title: home.titles.get(&found.rule).cloned().unwrap_or_default(),
            note: None,
            meta: self.count_text(found.count, found.paths.len()),
            info: String::new(),
            bar: Vec::new(),
        };
        home.findings.iter().map(card).collect()
    }

    fn batch_card(&self, batch: &BatchSummary) -> Card {
        let st = &self.st;
        let files = self.n("doneFiles", batch.counts.files, &[]);
        let hunks = self.n("hunks", batch.counts.hunks, &[]);
        let note = match batch.column {
            Column::Working => {
                let progress = self.progress.get(&batch.id).cloned();
                Some(st.warn.paint(progress.unwrap_or_default()))
            }
            Column::Failed => Some(st.fail.paint(batch.error.clone())),
            Column::Feedback if batch.questions > 0 => {
                Some(st.info.paint(self.n("questions", batch.questions, &[])))
            }
            Column::Feedback => {
                let versions = batch.files.iter().map(|f| f.versions).max().unwrap_or(0);
                let next = versions.max(1) + 1;
                Some(st.info.paint(self.t("revising", &[&next])))
            }
            Column::Review | Column::Done => None,
        };
        let (when, meta) = if batch.column == Column::Done {
            (String::new(), [stamp(batch.updated), files])
        } else {
            (self.ago(batch.created), [files, hunks])
        };
        Card {
            subject: Subject::Batch(batch.id.clone()),
            topic: batch.topic.clone(),
            title: batch.title.clone(),
            note: note.filter(|note| !note.content.is_empty()),
            meta: joined(&meta, " · "),
            // Age, provider and cost, like the app's cards.
            info: joined(
                &[when, batch.provider.clone(), cost_text(&batch.usage)],
                " · ",
            ),
            bar: self.progress_bar(&batch.counts, CARD_BAR),
        }
    }

    pub fn view_board(&mut self) -> Lines {
        let lanes = self.lanes();
        self.col = self.col.min(lanes.len() - 1);
        let cards = lanes[self.col].cards.len();
        self.row = self.row.min(cards.saturating_sub(1));

        // Empty columns shrink to a narrow strip, the others share the rest.
        let is_narrow = |at: usize| lanes[at].cards.is_empty() && at != self.col;
        let narrow = (0..lanes.len()).filter(|at| is_narrow(*at)).count();
        let wide = (lanes.len() - narrow).max(1);
        let width = self.width.saturating_sub(narrow * NARROW) / wide;
        let width = width.max(MIN_COLUMN);
        let height = self.body_height();
        let draw = |(at, lane): (usize, &Lane)| {
            if is_narrow(at) {
                return fit(self.view_strip(lane), NARROW, height);
            }
            let row = (at == self.col).then_some(self.row);
            fit(self.view_lane(lane, width, row), width, height)
        };
        beside(lanes.iter().enumerate().map(draw).collect())
    }

    /// A column without cards, its name written downwards.
    fn view_strip(&self, lane: &Lane) -> Lines {
        let mut lines: Lines = vec![
            lane.style.paint("0").into(),
            lane.style.paint("━".repeat(NARROW - 1)).into(),
        ];
        let name = self.caps(lane.key);
        lines.extend(name.chars().map(|c| Line::from(self.st.dim.paint(c))));
        lines
    }

    fn view_lane(&self, lane: &Lane, width: usize, row: Option<usize>) -> Lines {
        let count = lane.style.paint(format!("  {}", lane.cards.len()));
        let mut lines: Lines = vec![
            vec![self.st.dim.paint(self.caps(lane.key)), count].into(),
            lane.style.paint("━".repeat(width - 1)).into(),
        ];
        // The selected card stays in view.
        let drawn: Vec<Lines> = lane
            .cards
            .iter()
            .enumerate()
            .map(|(at, card)| self.view_card(card, width - 1, row == Some(at)))
            .collect();
        let room = self.body_height().saturating_sub(lines.len());
        let end: usize = drawn
            .iter()
            .take(row.map_or(0, |r| r + 1))
            .map(Vec::len)
            .sum();
        let first = end.saturating_sub(room);
        lines.extend(drawn.into_iter().flatten().skip(first));
        lines
    }

    fn view_card(&self, card: &Card, width: usize, is_selected: bool) -> Lines {
        let st = &self.st;
        let inner = width.saturating_sub(4);
        let mut body = Lines::new();
        let mut add = |text: &str, style: Style| {
            if !text.is_empty() {
                body.push(style.paint(trunc(text, inner)).into());
            }
        };
        add(&card.topic, st.tag);
        add(&card.title, st.strong);
        if let Some(note) = &card.note {
            add(&note.content, note.style);
        }
        add(&card.meta, st.dim);
        add(&card.info, st.dim);
        if !card.bar.is_empty() {
            body.push(card.bar.clone().into());
        }
        boxed(body, width, if is_selected { st.key } else { st.border })
    }
}

/// A time on this machine's clock, e.g. "31.01. 15:04".
pub fn stamp(time: jiff::Timestamp) -> String {
    let local = time.to_zoned(jiff::tz::TimeZone::system());
    local.strftime("%d.%m. %H:%M").to_string()
}
