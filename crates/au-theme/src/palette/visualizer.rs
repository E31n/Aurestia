//! Material palettes for the visualizer, independent of the app theme.
//! Scheme choices and the Faithful accent are adapted from sympHH. See NOTICE.md.
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::hct::Hct;
use serde::{Deserialize, Serialize};

use super::{Rgb, from_material, to_material};

/// Shared with the Android visualizer's `colorStyle` preference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorStyle {
    Vibrant,
    Expressive,
    Faithful,
    Mono,
    #[default]
    #[serde(other)]
    Tonal,
}

impl ColorStyle {
    pub const ALL: [Self; 5] = [Self::Tonal, Self::Vibrant, Self::Expressive, Self::Faithful, Self::Mono];

    /// Three spectrum colours and a contrasting neutral for the front of Halo.
    pub fn colors(self, source: Rgb, dark: bool) -> [Rgb; 4] {
        let variant = match self {
            Self::Tonal => Variant::TonalSpot,
            Self::Vibrant => Variant::Vibrant,
            Self::Expressive => Variant::Expressive,
            Self::Faithful => Variant::Fidelity,
            Self::Mono => Variant::Monochrome,
        };
        let source = to_material(source);
        let scheme = DynamicScheme::by_variant(source, &variant, dark, None);
        let mut main = scheme.primary_palette.tone(if dark { 80 } else { 34 });
        if self == Self::Faithful {
            let seed = Hct::new(source);
            if seed.get_chroma() >= 40.0 {
                main = Hct::from(
                    seed.get_hue(),
                    seed.get_chroma().max(80.0),
                    if dark { 62.0 } else { 42.0 },
                )
                .into();
            }
        }
        [
            main,
            scheme.tertiary_palette.tone(if dark { 71 } else { 42 }),
            scheme.secondary_palette.tone(if dark { 86 } else { 26 }),
            scheme.neutral_palette.tone(if dark { 91 } else { 12 }),
        ]
        .map(from_material)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn styles_are_distinct_and_mono_has_no_tint() {
        let seed = Rgb::new(43, 83, 221);
        for dark in [true, false] {
            let palettes = ColorStyle::ALL.map(|style| style.colors(seed, dark));
            for (index, palette) in palettes.iter().enumerate() {
                assert!(!palettes[..index].contains(palette));
            }
            for c in ColorStyle::Mono.colors(seed, dark) {
                assert!(c.r.abs_diff(c.g) <= 1 && c.g.abs_diff(c.b) <= 1);
            }
        }
    }
}
