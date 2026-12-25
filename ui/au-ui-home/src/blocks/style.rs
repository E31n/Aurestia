use au_contracts::home::SkinFonts;
use au_contracts::widget::Color;
use au_theme::skin::{DrawnGauge, DrawnLayer, DrawnTile};
use au_ui_kit::{Tokens, colour};
use gpui_kit::{Hsla, Pixels, px};

use crate::Tempo;

#[derive(Clone, PartialEq)]
pub(super) struct Appearance {
    pub instance: String,
    pub widget: String,
    pub unit: f32,
    pub look: DrawnTile,
    pub fonts: SkinFonts,
    pub override_font: bool,
    pub folder: Option<String>,
    pub emblem: Vec<DrawnLayer>,
    pub gauge: DrawnGauge,
    pub tokens: Tokens,
    pub tempo: Tempo,
    pub animate: bool,
}

impl Appearance {
    pub fn px(&self, units: f32) -> Pixels {
        px(self.unit * units.max(0.))
    }

    pub fn color(&self, value: &Color) -> Hsla {
        let t = self.tokens;
        match value {
            Color::Fixed(c) => colour(*c),
            Color::Token(name) => match name.as_str() {
                "accent" => colour(self.look.accent),
                "inkMuted" => colour(self.look.ink_muted),
                "inkSubtle" => t.ink_subtle,
                "background" => t.background,
                "surface" => t.surface,
                "surfaceRaised" => t.surface_raised,
                "overlay" => t.overlay,
                "scrim" => t.scrim,
                "border" => t.border,
                "borderStrong" => t.border_strong,
                "accentInk" => t.accent_ink,
                "accentSoft" => t.accent_soft,
                "accentSoftInk" => t.accent_soft_ink,
                "positive" => t.positive,
                "warning" => t.warning,
                "danger" => t.danger,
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
                _ => colour(self.look.ink),
            },
            _ => colour(self.look.ink),
        }
    }
}
