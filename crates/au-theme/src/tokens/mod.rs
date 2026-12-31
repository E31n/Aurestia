//! The colours of the app.

use au_contracts::theme::{Rgba, ThemeTokens};
use material_colors::color::Rgb as MaterialRgb;
use material_colors::hct::Hct;

pub use crate::palette::Rgb;
use crate::palette::{from_material, to_material};

const NEUTRAL_CHROMA: f64 = 8.0;

/// The seed of the neutral theme: greys, and a button as clear as the text.
pub const NEUTRAL_SEED: Rgb = Rgb::new(0x80, 0x80, 0x80);

/// A theme mode whose system value has already been resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedMode {
    Light,
    Dark,
    Amoled,
}

struct ModeSpec {
    background: f64,
    surface: f64,
    surface_raised: f64,
    border: f64,
    border_strong: f64,
    ink: (f64, f64),
    ink_muted: (f64, f64),
    ink_subtle: (f64, f64),
    accent: f64,
    accent_soft: f64,
    selection: f64,
    focus: f64,
    lyric_active: f64,
    lyric_idle: (f64, f64),
    viz: [f64; 3],
    positive: f64,
    warning: f64,
    danger: f64,
    dark: bool,
    black: bool,
}

impl ModeSpec {
    fn of(mode: ResolvedMode) -> Self {
        match mode {
            ResolvedMode::Light => Self {
                background: 95.0,
                surface: 98.5,
                surface_raised: 100.0,
                border: 85.0,
                border_strong: 66.0,
                ink: (24.0, 0.0),
                ink_muted: (40.0, 18.0),
                ink_subtle: (43.0, 28.0),
                accent: 40.0,
                accent_soft: 90.0,
                selection: 84.0,
                focus: 36.0,
                lyric_active: 36.0,
                lyric_idle: (43.0, 30.0),
                viz: [40.0, 34.0, 46.0],
                positive: 38.0,
                warning: 36.0,
                danger: 40.0,
                dark: false,
                black: false,
            },
            ResolvedMode::Dark => Self {
                background: 7.0,
                surface: 10.0,
                surface_raised: 14.0,
                border: 24.0,
                border_strong: 36.0,
                ink: (88.0, 100.0),
                ink_muted: (70.0, 86.0),
                ink_subtle: (62.0, 78.0),
                accent: 76.0,
                accent_soft: 22.0,
                selection: 30.0,
                focus: 80.0,
                lyric_active: 80.0,
                lyric_idle: (64.0, 76.0),
                viz: [76.0, 82.0, 70.0],
                positive: 76.0,
                warning: 78.0,
                danger: 72.0,
                dark: true,
                black: false,
            },
            ResolvedMode::Amoled => Self {
                background: 0.0,
                surface: 4.0,
                surface_raised: 7.0,
                border: 16.0,
                border_strong: 28.0,
                ink: (88.0, 100.0),
                ink_muted: (70.0, 86.0),
                ink_subtle: (62.0, 78.0),
                accent: 78.0,
                accent_soft: 16.0,
                selection: 24.0,
                focus: 82.0,
                lyric_active: 82.0,
                lyric_idle: (64.0, 76.0),
                viz: [78.0, 84.0, 72.0],
                positive: 76.0,
                warning: 78.0,
                danger: 72.0,
                dark: true,
                black: true,
            },
        }
    }
}

impl ModeSpec {
    /// How much of the blurred cover the veil lets through: enough to see its colours, not its shapes.
    fn veil(&self) -> u8 {
        match (self.dark, self.black) {
            (_, true) => 0xB8,
            (true, _) => 0x99,
            (false, _) => 0xB3,
        }
    }
}

fn tone(hue: f64, chroma: f64, lstar: f64) -> Rgb {
    let hct = Hct::from(hue, chroma, lstar);
    from_material(MaterialRgb::from(hct))
}

fn mix(tones: (f64, f64), amount: f64) -> f64 {
    tones.0 + (tones.1 - tones.0) * amount
}

pub(crate) fn translucent(colour: Rgb, alpha: u8) -> Rgba {
    Rgba((colour.to_u32() << 8) | u32::from(alpha))
}

fn linear(channel: u8) -> f32 {
    let value = f32::from(channel) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(colour: Rgb) -> f32 {
    0.2126 * linear(colour.r) + 0.7152 * linear(colour.g) + 0.0722 * linear(colour.b)
}

/// WCAG contrast ratio of two opaque colours, from 1 to 21.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f32 {
    let first = luminance(a);
    let second = luminance(b);
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// White words on a strong colour, dark ones where white could not be read.
pub fn words_on(fill: Rgba) -> Rgba {
    let [r, g, b, _] = fill.0.to_be_bytes();
    if contrast_ratio(Rgb::new(255, 255, 255), Rgb::new(r, g, b)) >= 4.5 {
        Rgba(0xFFFF_FFFF)
    } else {
        Rgba(0x1111_14FF)
    }
}

/// Moves `fg` towards black or white until it reaches `min` against `bg`.
pub fn ensure_contrast(fg: Rgb, bg: Rgb, min: f32) -> Rgb {
    if !min.is_finite() || min <= 1.0 || contrast_ratio(fg, bg) >= min {
        return fg;
    }
    let lighter = luminance(fg) >= luminance(bg);
    let preferred = if lighter {
        Rgb::new(255, 255, 255)
    } else {
        Rgb::new(0, 0, 0)
    };
    if contrast_ratio(preferred, bg) >= min {
        let hct = Hct::new(to_material(fg));
        let hue = hct.get_hue();
        let chroma = hct.get_chroma();
        let current = hct.get_tone();
        let (mut low, mut high) = if lighter { (current, 100.0) } else { (0.0, current) };
        for _ in 0..24 {
            let middle = (low + high) * 0.5;
            let passes = contrast_ratio(tone(hue, chroma, middle), bg) >= min;
            if lighter {
                if passes {
                    high = middle;
                } else {
                    low = middle;
                }
            } else if passes {
                low = middle;
            } else {
                high = middle;
            }
        }
        let mut search = if lighter { high } else { low };
        for _ in 0..32 {
            let candidate = tone(hue, chroma, search);
            if contrast_ratio(candidate, bg) >= min {
                return candidate;
            }
            search = if lighter {
                (search + 0.25).min(100.0)
            } else {
                (search - 0.25).max(0.0)
            };
        }
        return preferred;
    }
    let opposite = if lighter {
        Rgb::new(0, 0, 0)
    } else {
        Rgb::new(255, 255, 255)
    };
    if contrast_ratio(opposite, bg) >= min {
        opposite
    } else if contrast_ratio(preferred, bg) >= contrast_ratio(opposite, bg) {
        preferred
    } else {
        opposite
    }
}

/// Builds the tokens of a theme from a cover seed.
pub fn tokens(seed: Rgb, mode: ResolvedMode, contrast: u8) -> ThemeTokens {
    let seed_hct = Hct::new(to_material(seed));
    let neutral = seed_hct.get_chroma() < NEUTRAL_CHROMA;
    let hue = if neutral { 0.0 } else { seed_hct.get_hue() };
    let seed_chroma = seed_hct.get_chroma();
    let surface_chroma = if neutral {
        0.0
    } else {
        (seed_chroma * 0.12).clamp(2.0, 6.0)
    };
    let accent_chroma = if neutral { 0.0 } else { seed_chroma.clamp(24.0, 64.0) };
    let amount = f64::from(contrast.min(100)) / 100.0;
    let spec = ModeSpec::of(mode);

    let background = if spec.black {
        Rgb::new(0, 0, 0)
    } else {
        tone(hue, surface_chroma, spec.background)
    };
    let surface = tone(hue, surface_chroma, spec.surface);
    let surface_raised = tone(hue, surface_chroma, spec.surface_raised);
    let overlay = translucent(surface_raised, 0xF2);
    let scrim = if spec.dark {
        translucent(Rgb::new(0, 0, 0), if spec.black { 0xB3 } else { 0x8C })
    } else {
        translucent(Rgb::new(255, 255, 255), 0x8C)
    };
    let border = tone(hue, surface_chroma, spec.border);
    let border_strong = tone(hue, surface_chroma, spec.border_strong);
    let weakest = if spec.dark { surface_raised } else { background };

    let ink = ensure_contrast(tone(hue, surface_chroma, mix(spec.ink, amount)), weakest, 4.5);
    let ink_muted = ensure_contrast(tone(hue, surface_chroma, mix(spec.ink_muted, amount)), weakest, 4.5);
    let ink_subtle = ensure_contrast(tone(hue, surface_chroma, mix(spec.ink_subtle, amount)), weakest, 4.5);

    // A grey button in the middle of the scale looks switched off, so a neutral one is as strong as the text.
    let accent_tone = match (neutral, spec.dark) {
        (true, true) => 94.0,
        (true, false) => 16.0,
        (false, _) => spec.accent,
    };
    let accent = ensure_contrast(tone(hue, accent_chroma, accent_tone), weakest, 3.0);
    let accent_ink_base = if luminance(accent) > 0.179 {
        Rgb::new(0, 0, 0)
    } else {
        Rgb::new(255, 255, 255)
    };
    let accent_ink = ensure_contrast(accent_ink_base, accent, 4.5);
    let accent_soft = tone(hue, accent_chroma, spec.accent_soft);
    let accent_soft_ink = ensure_contrast(
        tone(hue, accent_chroma, if spec.dark { 90.0 } else { 24.0 }),
        accent_soft,
        4.5,
    );
    let selection = tone(hue, accent_chroma, spec.selection);
    let positive = ensure_contrast(tone(145.0, 48.0, spec.positive), weakest, 4.5);
    let warning = ensure_contrast(tone(80.0, 62.0, spec.warning), weakest, 4.5);
    let danger = ensure_contrast(tone(25.0, 68.0, spec.danger), weakest, 4.5);
    let focus = ensure_contrast(tone(hue, accent_chroma, spec.focus), weakest, 3.0);
    let lyric_active = ensure_contrast(tone(hue, accent_chroma, spec.lyric_active), weakest, 4.5);
    let lyric_idle = ensure_contrast(tone(hue, surface_chroma, mix(spec.lyric_idle, amount)), weakest, 4.5);
    let viz1 = ensure_contrast(tone(hue, accent_chroma, spec.viz[0]), weakest, 3.0);
    let viz2 = ensure_contrast(tone(hue + 30.0, accent_chroma * 0.85, spec.viz[1]), weakest, 3.0);
    let viz3 = ensure_contrast(tone(hue - 30.0, accent_chroma * 0.85, spec.viz[2]), weakest, 3.0);

    ThemeTokens {
        background: Rgba::from(background),
        surface: Rgba::from(surface),
        surface_raised: Rgba::from(surface_raised),
        overlay,
        scrim,
        border: Rgba::from(border),
        border_strong: Rgba::from(border_strong),
        ink: Rgba::from(ink),
        ink_muted: Rgba::from(ink_muted),
        ink_subtle: Rgba::from(ink_subtle),
        accent: Rgba::from(accent),
        accent_ink: Rgba::from(accent_ink),
        accent_soft: Rgba::from(accent_soft),
        accent_soft_ink: Rgba::from(accent_soft_ink),
        positive: Rgba::from(positive),
        warning: Rgba::from(warning),
        danger: Rgba::from(danger),
        focus: Rgba::from(focus),
        selection: Rgba::from(selection),
        lyric_active: Rgba::from(lyric_active),
        lyric_idle: Rgba::from(lyric_idle),
        viz1: Rgba::from(viz1),
        viz2: Rgba::from(viz2),
        viz3: Rgba::from(viz3),
        veil: translucent(background, spec.veil()),
        sheet: translucent(surface, 0xC7),
        sheet_strong: translucent(surface, 0xE0),
        sheet_edge: translucent(ink, 0x1F),
        hover: translucent(ink, 0x14),
        press: translucent(ink, 0x21),
    }
}
