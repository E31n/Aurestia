//! Palette lookup and text contrast shared by validation and drawing.

use au_contracts::home::Paint;
use au_contracts::theme::{Rgba, ThemeTokens};

use super::{SkinProblem, problem};
use crate::palette::Rgb;
use crate::tokens::{contrast_ratio, ensure_contrast};

#[derive(Clone, Debug, PartialEq)]
pub enum DrawnPaint {
    Solid(Rgba),
    Linear { angle: f32, stops: Vec<DrawnStop> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnStop {
    pub at: f32,
    pub color: Rgba,
}

pub(super) fn known(name: &str) -> bool {
    lookup(name, &ThemeTokens::default()).is_some()
}

pub(super) fn lookup(name: &str, t: &ThemeTokens) -> Option<Rgba> {
    Some(match name {
        "background" => t.background,
        "surface" => t.surface,
        "surfaceRaised" => t.surface_raised,
        "overlay" => t.overlay,
        "scrim" => t.scrim,
        "border" => t.border,
        "borderStrong" => t.border_strong,
        "ink" => t.ink,
        "inkMuted" => t.ink_muted,
        "inkSubtle" => t.ink_subtle,
        "accent" => t.accent,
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
        _ => return name.parse().ok(),
    })
}

pub(super) fn checked(name: &str, t: &ThemeTokens, path: &str, problems: &mut Vec<SkinProblem>) -> Rgba {
    lookup(name, t).unwrap_or_else(|| {
        problems.push(problem(path, "unknown colour"));
        t.ink
    })
}

pub(super) fn paint(fill: &Paint, t: &ThemeTokens, path: &str, problems: &mut Vec<SkinProblem>) -> DrawnPaint {
    match fill {
        Paint::Solid(name) => DrawnPaint::Solid(checked(name, t, path, problems)),
        Paint::Linear { angle, stops } if stops.len() >= 2 && angle.is_finite() => {
            let mut previous = 0.0;
            let stops = stops
                .iter()
                .enumerate()
                .map(|(i, stop)| {
                    if !(previous..=1.0).contains(&stop.at) {
                        problems.push(problem(
                            format!("{path}.stops[{i}].at"),
                            "expected ordered stops from 0 to 1",
                        ));
                    }
                    previous = stop.at;
                    DrawnStop {
                        at: stop.at,
                        color: checked(&stop.color, t, &format!("{path}.stops[{i}].color"), problems),
                    }
                })
                .collect();
            DrawnPaint::Linear { angle: *angle, stops }
        }
        _ => {
            problems.push(problem(path, "expected a colour or a gradient with at least two stops"));
            DrawnPaint::Solid(t.surface)
        }
    }
}

fn rgb(c: Rgba) -> Rgb {
    Rgb::from_u32(c.0 >> 8)
}

fn mix(a: Rgb, b: Rgb, weight: u32) -> Rgb {
    let channel = |x: u8, y: u8| ((u32::from(x) * (255 - weight) + u32::from(y) * weight + 127) / 255) as u8;
    Rgb::new(channel(a.r, b.r), channel(a.g, b.g), channel(a.b, b.b))
}

fn over(foreground: Rgba, background: Rgb) -> Rgb {
    mix(background, rgb(foreground), foreground.0 & 255)
}

impl DrawnPaint {
    /// Composite transparent tiles over the theme background. Check the ramp too:
    /// two high-contrast endpoints can have a low-contrast colour between them.
    fn weakest(&self, ink: Rgba, backdrop: Rgba) -> (f32, Rgb) {
        let bg = rgb(backdrop);
        let mut weakest = (f32::INFINITY, bg);
        let mut sample = |fill| {
            let ratio = contrast_ratio(over(ink, fill), fill);
            if ratio < weakest.0 {
                weakest = (ratio, fill);
            }
        };
        match self {
            Self::Solid(c) => sample(over(*c, bg)),
            Self::Linear { stops, .. } => {
                for pair in stops.windows(2) {
                    let a = over(pair[0].color, bg);
                    let b = over(pair[1].color, bg);
                    sample(a);
                    if pair[0].at < pair[1].at {
                        for weight in (15..255).step_by(15) {
                            sample(mix(a, b, weight));
                        }
                    }
                    sample(b);
                }
            }
        }
        weakest
    }

    /// Nothing is painted, so what lies behind is not known here.
    pub(super) fn is_clear(&self) -> bool {
        matches!(self, Self::Solid(c) if c.0 & 255 == 0)
    }

    pub(super) fn readable(&self, ink: Rgba, backdrop: Rgba) -> bool {
        self.weakest(ink, backdrop).0 >= 4.5
    }

    /// Whether a shape in this colour can be told from the fill at all.
    pub(super) fn shows(&self, colour: Rgba, backdrop: Rgba) -> bool {
        let (ratio, near) = self.weakest(colour, backdrop);
        // Red on blue is plain to see, though both are equally bright.
        let c = rgb(colour);
        let apart = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        ratio >= 1.5 || apart(c.r, near.r) + apart(c.g, near.g) + apart(c.b, near.b) >= 110 * 110
    }

    /// The fill at its start, without what shines through.
    pub(super) fn solid(&self, backdrop: Rgba) -> Rgba {
        let first = match self {
            Self::Solid(c) => *c,
            Self::Linear { stops, .. } => stops.first().map_or(backdrop, |stop| stop.color),
        };
        Rgba::from(over(first, rgb(backdrop)))
    }

    pub(super) fn text(&self, ink: Rgba, backdrop: Rgba) -> Rgba {
        let (ratio, worst) = self.weakest(ink, backdrop);
        if ratio >= 4.5 {
            return ink;
        }
        let adjusted = Rgba::from(ensure_contrast(rgb(ink), worst, 4.5));
        if self.readable(adjusted, backdrop) {
            return adjusted;
        }
        let white = Rgba(0xffffffff);
        let black = Rgba(0x000000ff);
        if self.weakest(white, backdrop).0 > self.weakest(black, backdrop).0 {
            white
        } else {
            black
        }
    }
}
