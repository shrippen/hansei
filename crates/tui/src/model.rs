//! What the terminal interface knows, and the messages that change it.
//!
//! ```text
//! key, event, answer ─► Msg ─► Model::update ─► commands ─► (threads, core) ─► Msg …
//!                                   └─► Model::view ─► lines
//! ```

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use hansei_batch::{Scope, Usage};
use hansei_config::Style;
use hansei_diff::Mode;
use hansei_service::{
    Api, BatchSummary, BatchView, CompareView, DecideResult, Error, Estimate, Event, FileView,
    FindingsView, Freshness, HomeView, HunkView, JournalView, Layout, RuleSectionView, Secrets,
    SettingsView, StatusView,
};
use ratatui::crossterm::event::{KeyEvent, MouseEvent};

use crate::field::Field;
use crate::settings::Editing;
use crate::theme::Styles;

const TOAST_TIME: Duration = Duration::from_secs(4);
pub const CONTEXT: i64 = 3;
const JOURNAL_MAX: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Start,
    Review,
    Board,
    Journal,
    Settings,
    Task,
}

/// What the line at the bottom collects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Feedback,
    Reason,
    Key,
    Setting,
}

/// Which part of a new task takes the keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TaskPart {
    #[default]
    Text,
    Folders,
}

/// What a click hits.
pub enum Target {
    Batch(String),
    File(String),
    Hunk(usize),
}

/// A clickable area of the last frame.
pub struct Hit {
    pub y: usize,
    /// From, to (without).
    pub x: (usize, usize),
    pub target: Target,
}

/// A comparison over the whole screen.
pub struct Overlay {
    pub title: String,
    pub compare: CompareView,
}

/// A proposal to open in your editor.
pub struct External {
    pub batch: String,
    pub path: String,
}

pub enum Msg {
    Nothing,
    Key(KeyEvent),
    Mouse(MouseEvent),
    Paste(String),
    Size(u16, u16),
    Event(Event),
    Status(Box<StatusView>),
    Home(Box<HomeView>),
    Batches(Vec<BatchSummary>),
    Batch(Box<BatchView>),
    File(Box<FileView>),
    Journal(Vec<JournalView>),
    /// A write was taken back.
    JournalChanged,
    Settings(Box<SettingsView>),
    Estimate(Estimate),
    /// You stopped typing after this many keys.
    Typed(usize),
    Overlay(Overlay),
    Decided(Box<DecideResult>),
    Failed(String),
    /// A task or feedback did not start; its text is kept.
    Refused {
        error: String,
        text: String,
    },
    Toast(String),
    Open {
        batch: String,
        path: String,
    },
    Findings(Box<FindingsView>),
    Rule(RuleSectionView),
}

/// Work for the background.
pub type Command = Box<dyn FnOnce(&dyn Api) -> Msg + Send>;
pub type Commands = Vec<Command>;

/// Asks the core in the background; an error shows instead of an empty screen.
pub fn load<T>(
    get: impl FnOnce(&dyn Api) -> Result<T, Error> + Send + 'static,
    message: impl FnOnce(T) -> Msg + Send + 'static,
) -> Commands {
    vec![Box::new(move |api| match get(api) {
        Ok(value) => message(value),
        Err(error) => Msg::Failed(error.to_string()),
    })]
}

/// Like [`load`] for calls whose result arrives as events.
pub fn act<T>(call: impl FnOnce(&dyn Api) -> Result<T, Error> + Send + 'static) -> Commands {
    load(call, |_| Msg::Nothing)
}

/// The whole state.
pub struct Model {
    pub lang: String,
    pub style: Style,
    pub st: Styles,
    pub width: usize,
    pub height: usize,
    pub is_over: bool,
    pub external: Option<External>,

    pub screen: Screen,
    pub back: Screen,
    pub is_help: bool,

    pub status: Option<StatusView>,
    pub home: Option<HomeView>,
    pub batches: Vec<BatchSummary>,

    // Review
    pub batch_id: String,
    pub batch: Option<BatchView>,
    pub path: String,
    pub file: Option<FileView>,
    pub hunk: usize,
    pub mode: Mode,
    pub secrets: Secrets,
    pub scroll: usize,
    pub done: Option<DecideResult>,
    pub rule: Option<RuleSectionView>,
    pub overlay: Option<Overlay>,
    pub hits: Vec<Hit>,

    // Start page: the rule whose findings are open
    pub expanded: String,
    pub findings: Option<FindingsView>,

    // Board and start page
    pub col: usize,
    pub row: usize,

    pub journal: Vec<JournalView>,
    pub journal_row: usize,

    pub settings: Option<SettingsView>,
    pub settings_row: usize,
    pub editing: Option<Editing>,
    pub key_for: String,

    // New task
    pub task: Field,
    pub task_part: TaskPart,
    pub picked: BTreeSet<String>,
    pub scope_row: usize,
    pub task_provider: usize,
    pub find_only: bool,
    pub estimate: Option<Estimate>,
    pub typed: usize,
    /// The text of a refused task, for the next try.
    pub draft: String,

    // The line at the bottom
    pub input: Option<Input>,
    pub line: Field,
    pub scope: Scope,
    pub quick: String,
    pub remember: bool,
    pub again: bool,

    pub toast: Option<(String, Instant)>,
    pub error: String,
    pub ai_text: HashMap<String, String>,
    pub progress: HashMap<String, String>,
    pub live: HashMap<String, Usage>,
}

impl Model {
    pub fn new(lang: &str, style: Style) -> Self {
        Self {
            lang: lang.to_owned(),
            style,
            st: Styles::new(style),
            width: 0,
            height: 0,
            is_over: false,
            external: None,
            screen: Screen::Start,
            back: Screen::Start,
            is_help: false,
            status: None,
            home: None,
            batches: Vec::new(),
            batch_id: String::new(),
            batch: None,
            path: String::new(),
            file: None,
            hunk: 0,
            mode: Mode::Split,
            secrets: Secrets::Masked,
            scroll: 0,
            done: None,
            rule: None,
            overlay: None,
            hits: Vec::new(),
            expanded: String::new(),
            findings: None,
            col: 0,
            row: 0,
            journal: Vec::new(),
            journal_row: 0,
            settings: None,
            settings_row: 0,
            editing: None,
            key_for: String::new(),
            task: Field::default(),
            task_part: TaskPart::Text,
            picked: BTreeSet::new(),
            scope_row: 0,
            task_provider: 0,
            find_only: false,
            estimate: None,
            typed: 0,
            draft: String::new(),
            input: None,
            line: Field::default(),
            scope: Scope::Hunk,
            quick: String::new(),
            remember: false,
            again: false,
            toast: None,
            error: String::new(),
            ai_text: HashMap::new(),
            progress: HashMap::new(),
            live: HashMap::new(),
        }
    }

    /// Everything the first screen needs.
    pub fn start() -> Commands {
        let mut commands = Self::load_status();
        commands.extend(Self::load_home());
        commands.extend(Self::load_batches());
        commands
    }

    pub fn load_status() -> Commands {
        load(|api| api.status(), |view| Msg::Status(Box::new(view)))
    }

    pub fn load_home() -> Commands {
        load(|api| api.home(), |view| Msg::Home(Box::new(view)))
    }

    pub fn load_batches() -> Commands {
        load(|api| api.batches(), Msg::Batches)
    }

    pub fn load_journal() -> Commands {
        load(|api| api.journal(JOURNAL_MAX), Msg::Journal)
    }

    pub fn load_settings() -> Commands {
        load(|api| api.settings(), |view| Msg::Settings(Box::new(view)))
    }

    pub fn load_findings() -> Commands {
        load(
            |api| api.findings(Freshness::Cached),
            |view| Msg::Findings(Box::new(view)),
        )
    }

    pub fn load_batch(&self) -> Commands {
        let id = self.batch_id.clone();
        if id.is_empty() {
            return Vec::new();
        }
        load(move |api| api.batch(&id), |view| Msg::Batch(Box::new(view)))
    }

    pub fn load_file(&self) -> Commands {
        let (id, path) = self.place();
        if id.is_empty() || path.is_empty() {
            return Vec::new();
        }
        let (layout, secrets) = (self.layout(), self.secrets);
        load(
            move |api| api.file(&id, &path, layout, secrets),
            |view| Msg::File(Box::new(view)),
        )
    }

    /// The batch and file on the review screen.
    pub fn place(&self) -> (String, String) {
        (self.batch_id.clone(), self.path.clone())
    }

    pub fn layout(&self) -> Layout {
        Layout {
            mode: self.mode,
            context: CONTEXT,
        }
    }

    pub fn current_hunk(&self) -> Option<&HunkView> {
        self.file.as_ref()?.hunks.get(self.hunk)
    }

    pub fn show_toast(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now() + TOAST_TIME));
    }
}

/// An index after a step down, within `len` items.
pub fn down(at: usize, len: usize) -> usize {
    (at + 1).min(len.saturating_sub(1))
}
