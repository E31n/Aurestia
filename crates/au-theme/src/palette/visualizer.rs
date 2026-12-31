//! Material schemes shared by the app and the visualizer. Adapted from sympHH, see NOTICE.md.
// Copyright (C) Ichi-Kawaii

use au_contracts::theme::ThemeTokens;
use material_colors::dynamic_color::{DynamicScheme, Variant};
use material_colors::hct::Hct;
use material_colors::scheme::Scheme;
use serde::{Deserialize, Serialize};

use super::{Rgb, from_material, to_material};
use crate::tokens::{ResolvedMode, ensure_contrast, translucent};

/// Stable names shared with Android and older visualizer preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorStyle {
    Tonal,
    Expressive,
    Faithful,
    Mono,
    #[default]
    #[serde(other)]
    Vibrant,
}

impl ColorStyle {
    pub const ALL: [Self; 5] = [Self::Tonal, Self::Vibrant, Self::Expressive, Self::Faithful, Self::Mono];

    pub const SETTING: &'static str = "appearance.colorStyle";

    pub const fn name(self) -> &'static str {
        match self {
            Self::Tonal => "tonal",
            Self::Vibrant => "vibrant",
            Self::Expressive => "expressive",
            Self::Faithful => "faithful",
            Self::Mono => "mono",
        }
    }

    fn scheme(self, source: Rgb, dark: bool, contrast: u8) -> Scheme {
        let variant = match self {
            Self::Tonal => Variant::TonalSpot,
            Self::Vibrant => Variant::Vibrant,
            Self::Expressive => Variant::Expressive,
            Self::Faithful => Variant::Fidelity,
            Self::Mono => Variant::Monochrome,
        };
        let source = to_material(source);
        let level = f64::from(contrast.min(100)) / 100.;
        let mut scheme = Scheme::from(DynamicScheme::by_variant(source, &variant, dark, Some(level)));
        if self == Self::Faithful && dark {
            let seed = Hct::new(source);
            if seed.get_chroma() >= 40. {
                scheme.primary = Hct::from(seed.get_hue(), seed.get_chroma().max(80.), 58.).into();
                scheme.on_primary = Hct::from(seed.get_hue(), 30., 6.).into();
            }
        }
        scheme
    }

    /// The scheme's fallback spectrum and Halo rim, when no artwork is available.
    pub fn colors(self, source: Rgb, dark: bool) -> [Rgb; 4] {
        let s = self.scheme(source, dark, 0);
        [s.primary, s.tertiary, s.secondary, s.on_surface].map(from_material)
    }

    /// Resolve full Material roles, retaining the app's semantic colours and translucency.
    pub fn apply_to(self, mut t: ThemeTokens, source: Rgb, mode: ResolvedMode, contrast: u8) -> ThemeTokens {
        let dark = mode != ResolvedMode::Light;
        let s = self.scheme(source, dark, contrast);
        let (background, surface, raised) = if mode == ResolvedMode::Amoled {
            (Rgb::default(), Rgb::from_u32(0x0c0c0c), Rgb::from_u32(0x161616))
        } else {
            [s.surface, s.surface_container, s.surface_container_high]
                .map(from_material)
                .into()
        };
        // Material raises dark surfaces towards white and light ones towards black.
        let readable = |color| ensure_contrast(from_material(color), raised, 4.5);
        let ink = readable(s.on_surface);
        let accent = readable(s.primary);
        let soft = from_material(s.primary_container);
        t.background = background.into();
        t.surface = surface.into();
        t.surface_raised = raised.into();
        t.overlay = translucent(raised, 0xf2);
        t.veil = translucent(background, t.veil.0 as u8);
        t.sheet = translucent(surface, 0xc7);
        t.sheet_strong = translucent(surface, 0xe0);
        t.sheet_edge = translucent(ink, 0x1f);
        t.hover = translucent(ink, 0x14);
        t.press = translucent(ink, 0x21);
        t.border = from_material(s.outline_variant).into();
        t.border_strong = from_material(s.outline).into();
        t.ink = ink.into();
        t.ink_muted = readable(s.on_surface_variant).into();
        t.ink_subtle = readable(s.outline).into();
        t.accent = accent.into();
        t.accent_ink = ensure_contrast(from_material(s.on_primary), accent, 4.5).into();
        t.accent_soft = soft.into();
        t.accent_soft_ink = ensure_contrast(from_material(s.on_primary_container), soft, 4.5).into();
        t.selection = from_material(s.secondary_container).into();
        for status in [&mut t.positive, &mut t.warning, &mut t.danger] {
            *status = ensure_contrast(Rgb::from_u32(status.0 >> 8), raised, 4.5).into();
        }
        t.focus = t.accent;
        t.lyric_active = t.accent;
        t.lyric_idle = t.ink_muted;
        t.viz1 = t.accent;
        t.viz2 = readable(s.tertiary).into();
        t.viz3 = readable(s.secondary).into();
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expressive_turns_a_violet_source_into_a_cyan_primary() {
        let source = Rgb::new(170, 56, 201);
        let base = crate::tokens::tokens(source, ResolvedMode::Dark, 0);
        let t = ColorStyle::Expressive.apply_to(base, source, ResolvedMode::Dark, 0);
        let [r, g, b, _] = t.accent.0.to_be_bytes();
        assert!(g > 160 && b > 160 && r < 120, "expected cyan, got {:?}", t.accent);
        assert_eq!(t.focus, t.accent);
        assert_eq!(t.lyric_active, t.accent);
        assert_eq!(t.viz1, t.accent);
    }

    #[test]
    fn scheme_text_contrasts_with_surfaces_and_buttons() {
        let rgb = |c: au_contracts::theme::Rgba| Rgb::from_u32(c.0 >> 8);
        for mode in [ResolvedMode::Light, ResolvedMode::Dark, ResolvedMode::Amoled] {
            for style in ColorStyle::ALL {
                for contrast in [0, 100] {
                    let seed = Rgb::new(238, 23, 65);
                    let base = crate::tokens::tokens(seed, mode, contrast);
                    let t = style.apply_to(base, seed, mode, contrast);
                    for (text, fill) in [
                        (t.ink, t.background),
                        (t.ink_muted, t.surface),
                        (t.ink_subtle, t.surface_raised),
                        (t.accent, t.surface_raised),
                        (t.accent_ink, t.accent),
                        (t.accent_soft_ink, t.accent_soft),
                    ] {
                        assert!(
                            crate::tokens::contrast_ratio(rgb(text), rgb(fill)) >= 4.5,
                            "{mode:?} {style:?} {contrast}: {text:?} on {fill:?}"
                        );
                    }
                }
            }
        }
    }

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
