use au_contracts::home::SkinFonts;
use au_contracts::ids::CoverId;
use au_contracts::widget::Color;
use au_theme::skin::{DrawnCutout, DrawnGauge, DrawnLayer, DrawnTile};
use au_ui_kit::cover::tint;
use au_ui_kit::{Tokens, colour};
use gpui_kit::{App, Hsla, Pixels, Window, px};

use crate::Tempo;

#[derive(Clone, PartialEq)]
pub(super) struct Appearance {
    pub instance: String,
    pub widget: String,
    pub unit: f32,
    pub look: DrawnTile,
    pub fonts: SkinFonts,
    /// For titles of one line, if this tile wants them cut out.
    pub cutout: Option<DrawnCutout>,
    pub override_font: bool,
    pub folder: Option<String>,
    pub emblem: Vec<DrawnLayer>,
    pub sign_picture: Option<au_contracts::home::ArtState>,
    pub gauge: DrawnGauge,
    pub tokens: Tokens,
    pub tempo: Tempo,
    pub animate: bool,
    pub moves: bool,
}

impl Appearance {
    pub fn px(&self, units: f32) -> Pixels {
        px(self.unit * units.max(0.))
    }

    pub fn offset(&self, units: f32) -> Pixels {
        px(self.unit * units)
    }

    /// The app's own colours are made for the app's ground. A tile can be light in a dark app.
    fn on_paper(&self, mut c: Hsla) -> Hsla {
        if colour(self.look.ink).l < 0.5 {
            c.l = c.l.min(0.36);
        } else {
            c.l = c.l.max(0.55);
        }
        c
    }

    /// Words in the tile's ink stand on it, and a dark tile keeps its light ink in a light app.
    fn under_ink(&self, mut scrim: Hsla) -> Hsla {
        scrim.l = if colour(self.look.ink).l < 0.5 { 1. } else { 0. };
        scrim
    }

    pub fn color(&self, value: &Color, window: &mut Window, cx: &mut App) -> Hsla {
        let t = self.tokens;
        match value {
            Color::Fixed(c) => colour(*c),
            Color::Token(name) => match name.as_str() {
                "accent" => colour(self.look.accent),
                "inkMuted" => colour(self.look.ink_muted),
                "inkSubtle" => self.on_paper(t.ink_subtle),
                "background" => t.background,
                "surface" => t.surface,
                "surfaceRaised" => t.surface_raised,
                "overlay" => t.overlay,
                "scrim" => self.under_ink(t.scrim),
                "border" => t.border,
                "borderStrong" => t.border_strong,
                "accentInk" => colour(self.look.accent_ink),
                "accentSoft" => t.accent_soft,
                "accentSoftInk" => t.accent_soft_ink,
                "positive" => self.on_paper(t.positive),
                "warning" => self.on_paper(t.warning),
                "danger" => self.on_paper(t.danger),
                "focus" => t.focus,
                "selection" => t.selection,
                "lyricActive" => t.lyric_active,
                "lyricIdle" => t.lyric_idle,
                "viz1" => t.viz1,
                "viz2" => t.viz2,
                "viz3" => t.viz3,
                "veil" => t.veil,
                "sheet" => t.sheet,
                "sheetStrong" => t.sheet_strong,
                "sheetEdge" => t.sheet_edge,
                "hover" => t.hover,
                "press" => t.press,
                _ => {
                    let ink = colour(self.look.ink);
                    let (id, foreground) = if let Some(id) = name.strip_prefix("cover:") {
                        (id, false)
                    } else if let Some(id) = name.strip_prefix("coverInk:") {
                        (id, true)
                    } else {
                        return ink;
                    };
                    let pair = id.parse().ok().and_then(|id| tint(CoverId(id), window, cx));
                    if foreground {
                        pair.map_or(ink, |pair| pair.ink)
                    } else {
                        pair.map_or(t.surface_raised, |pair| pair.main)
                    }
                }
            },
            _ => colour(self.look.ink),
        }
    }
}
