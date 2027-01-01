//! The colours of the three styles. System uses the terminal's own colours, so it follows its
//! scheme; the Kante styles read the synced palette.

use hansei_config::Style as Choice;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;
use serde_json::Value;

const PALETTE: &str = include_str!("../../../tui/kante/palette.json");

/// Writes text in a style.
pub trait Paint {
    fn paint(self, text: impl Into<String>) -> Span<'static>;
}

impl Paint for Style {
    fn paint(self, text: impl Into<String>) -> Span<'static> {
        Span::styled(text.into(), self)
    }
}

/// The colours by their role.
struct Palette {
    field: Color,
    border: Color,
    text: Color,
    strong: Color,
    muted: Color,
    dim: Color,
    accent: Color,
    accent_fg: Color,
    add: Color,
    del: Color,
    add_bg: Color,
    del_bg: Color,
    info: Color,
    ok: Color,
    warn: Color,
    hl: Color,
    tag: Color,
    fail: Color,
}

impl Palette {
    fn of(choice: Choice) -> Self {
        match choice {
            Choice::System => Self::system(),
            Choice::Kante => Self::kante(),
            Choice::KanteLight => Self::kante_light(),
        }
    }

    /// The colours 0 to 15, whatever the terminal's scheme makes of them.
    fn system() -> Self {
        let ansi = Color::Indexed;
        Self {
            field: ansi(8),
            border: ansi(8),
            text: Color::Reset,
            strong: ansi(15),
            muted: ansi(7),
            dim: ansi(8),
            accent: ansi(3),
            accent_fg: ansi(0),
            add: ansi(2),
            del: ansi(1),
            add_bg: ansi(22),
            del_bg: ansi(52),
            info: ansi(4),
            ok: ansi(6),
            warn: ansi(3),
            hl: ansi(5),
            tag: ansi(5),
            fail: ansi(1),
        }
    }

    fn kante() -> Self {
        let palette = tokens();
        let back = |name: &str| color(&palette["backgrounds"][name]);
        let fore = |name: &str| color(&palette["foregrounds"][name]);
        let bright = |name: &str| color(&palette["semantic"][name]["bright"]);
        let faded = |name: &str| color(&palette["semantic"][name]["faded"]);
        Self {
            field: back("bg1"),
            border: back("bg2"),
            text: fore("fg1"),
            strong: fore("fg0"),
            muted: fore("fg2"),
            dim: fore("fg3"),
            accent: bright("yellow"),
            accent_fg: back("bg-hard"),
            add: bright("green"),
            del: bright("red"),
            add_bg: faded("green"),
            del_bg: faded("red"),
            info: bright("blue"),
            ok: bright("aqua"),
            warn: bright("yellow"),
            hl: bright("orange"),
            tag: bright("purple"),
            fail: bright("red"),
        }
    }

    fn kante_light() -> Self {
        let palette = tokens();
        let light = &palette["light"];
        let back = |name: &str| color(&light["backgrounds"][name]);
        let fore = |name: &str| color(&light["foregrounds"][name]);
        let semantic = |name: &str| color(&light["semantic"][name]);
        Self {
            field: back("bg1"),
            border: back("bg2"),
            text: fore("fg1"),
            strong: fore("fg0"),
            muted: fore("fg2"),
            dim: fore("fg3"),
            accent: semantic("yellow"),
            accent_fg: back("bg-void"),
            add: semantic("green"),
            del: semantic("red"),
            add_bg: back("bg-hard"),
            del_bg: back("bg-hard"),
            info: semantic("blue"),
            ok: semantic("aqua"),
            warn: semantic("yellow"),
            hl: semantic("orange"),
            tag: semantic("purple"),
            fail: semantic("red"),
        }
    }
}

fn tokens() -> Value {
    serde_json::from_str(PALETTE).unwrap_or_default()
}

/// A colour like "#fabd2f"; a missing one is the terminal's own.
fn color(hex: &Value) -> Color {
    let hex = hex.as_str().unwrap_or_default();
    hex.parse().unwrap_or(Color::Reset)
}

/// The styles of everything that is drawn.
#[derive(Clone, Copy)]
pub struct Styles {
    pub base: Style,
    pub strong: Style,
    pub muted: Style,
    pub dim: Style,
    pub key: Style,
    pub add: Style,
    pub del: Style,
    pub add_word: Style,
    pub del_word: Style,
    /// Hatching, empty bars, frames.
    pub border: Style,
    pub ok: Style,
    pub info: Style,
    pub warn: Style,
    pub tag: Style,
    pub fail: Style,
    pub hl: Style,
    pub selected: Style,
    pub bar: Style,
}

impl Styles {
    pub fn new(choice: Choice) -> Self {
        let p = Palette::of(choice);
        let fg = |color| Style::new().fg(color);
        let bold = Modifier::BOLD;
        Self {
            base: fg(p.text),
            strong: fg(p.strong).add_modifier(bold),
            muted: fg(p.muted),
            dim: fg(p.dim),
            key: fg(p.accent).add_modifier(bold),
            add: fg(p.add),
            del: fg(p.del),
            add_word: fg(p.strong).bg(p.add_bg).add_modifier(bold),
            del_word: fg(p.strong)
                .bg(p.del_bg)
                .add_modifier(Modifier::CROSSED_OUT),
            border: fg(p.border),
            ok: fg(p.ok),
            info: fg(p.info),
            warn: fg(p.warn),
            tag: fg(p.tag),
            fail: fg(p.fail),
            hl: fg(p.hl),
            selected: fg(p.strong).bg(p.field),
            bar: fg(p.accent_fg).bg(p.accent).add_modifier(bold),
        }
    }
}
