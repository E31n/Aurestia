//! A shared fill for the interface, including components that paint their own progress.
use gpui_kit::component::Theme;
use gpui_kit::{Background, Hsla, linear_color_stop, linear_gradient};

use super::{Tokens, mix};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct AccentStops {
    strong: Hsla,
    soft: Hsla,
}

// The visualizer's second hue follows the album. Keep the lightness and alpha
// of the corresponding control and check its label at both ends and the middle.
fn second_stop(start: Hsla, hue: Hsla, ink: Hsla, surface: Hsla) -> Hsla {
    let luminance = |colour: Hsla| {
        let rgb = gpui_kit::Rgba::from(colour);
        crate::backdrop::relative_luminance([rgb.r * 255., rgb.g * 255., rgb.b * 255.])
    };
    let text = luminance(ink);
    let readable = |colour| crate::backdrop::contrast_ratio(text, luminance(surface.blend(colour))) >= 4.5;
    let mut end = Hsla { h: hue.h, ..start };
    if start.s < 0.04 || (start.h - hue.h).abs() < 0.025 {
        // A deliberately neutral theme still gets a subtle change in tone.
        end.l = if start.l > 0.5 { start.l - 0.08 } else { start.l + 0.08 };
    }
    for _ in 0..6 {
        if readable(end) && readable(mix(start, end, 0.5)) {
            return end;
        }
        end = mix(start, end, 0.5);
    }
    start
}

fn fill_between(start: Hsla, end: Hsla) -> Background {
    if start == end {
        start.into()
    } else {
        linear_gradient(90., linear_color_stop(start, 0.), linear_color_stop(end, 1.))
    }
}

impl Tokens {
    pub(super) fn with_gradient(mut self, enabled: bool) -> Self {
        self.stops = enabled.then(|| AccentStops {
            strong: second_stop(self.accent, self.viz2, self.accent_ink, self.surface),
            soft: second_stop(self.accent_soft, self.viz2, self.accent_soft_ink, self.surface),
        });
        self
    }

    pub fn gradient_enabled(&self) -> bool {
        self.stops.is_some()
    }

    /// The shared accent for progress, playback and primary controls.
    pub fn accent_fill(&self) -> Background {
        fill_between(self.accent, self.accent_at(1.))
    }

    pub(crate) fn reversed_accent_fill(&self) -> Background {
        fill_between(self.accent_at(1.), self.accent)
    }

    /// Sample one continuous ramp for a waveform made up of separate shapes.
    pub fn accent_at(&self, share: f32) -> Hsla {
        self.stops
            .map_or(self.accent, |stops| mix(self.accent, stops.strong, share.clamp(0., 1.)))
    }

    pub fn accent_soft_fill(&self) -> Background {
        self.soft_over(self.accent_soft, 1.)
    }

    pub(crate) fn soft_over(&self, base: Hsla, amount: f32) -> Background {
        let end = self.stops.map_or(self.accent_soft, |stops| stops.soft);
        fill_between(mix(base, self.accent_soft, amount), mix(base, end, amount))
    }

    /// A surface tinted by both stops, preserving the original tint in single-colour mode.
    pub fn accent_tint(&self, base: Hsla, amount: f32) -> Background {
        fill_between(mix(base, self.accent, amount), mix(base, self.accent_at(1.), amount))
    }

    pub(super) fn apply_accents(&self, theme: &mut Theme) {
        // Keep a solid representative colour for text, borders and focus rings.
        // Fill-capable controls read their renderable background from the same token.
        if self.stops.is_some() {
            let primary = self.accent_fill();
            let hover = self.accent_tint(self.ink, 0.88);
            let active = self.accent_tint(self.background, 0.84);
            let fills = &mut theme.tokens;
            fills.primary.background = primary;
            fills.primary_hover.background = hover;
            fills.primary_active.background = active;
            fills.button_primary.background = primary;
            fills.button_primary_hover.background = hover;
            fills.button_primary_active.background = active;
            fills.slider_bar.background = primary;
            fills.slider_thumb.background = primary;
            fills.progress_bar.background = primary;
            fills.list_active.background = self.accent_soft_fill();
            fills.table_active.background = self.accent_tint(self.background, 0.28);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::brand;

    #[test]
    fn single_colour_also_stays_flat_during_a_theme_transition() {
        let tokens = Tokens::from(&brand());
        assert_ne!(tokens.accent_at(0.), tokens.accent_at(1.));
        let soft = tokens.stops.unwrap().soft;
        assert_eq!(soft.a, tokens.accent_soft.a);
        assert_ne!(
            tokens.accent_soft, soft,
            "translucent accents are read against the surface"
        );
        let flat = tokens.with_gradient(false);
        for frame in [flat, tokens.blend(&flat, 0.5)] {
            assert_eq!(frame.accent_at(0.25), frame.accent);
            assert_eq!(frame.accent_fill(), Background::from(frame.accent));
            assert_eq!(frame.accent_soft_fill(), Background::from(frame.accent_soft));
        }
    }
}
