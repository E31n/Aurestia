//! Resolve each layer against the same responsive baseline. Editing the original must
//! never move the baseline for a reading or subtitle that still uses automatic sizing.

use au_contracts::engine::SettingsSlice;
use au_contracts::lyrics::Voice;
use au_ui_kit::sung_line::{AnnotationStyles, LyricFont};
use gpui_kit::px;
use serde::{Deserialize, Serialize};

use super::metrics::{font_sizes, line_gap, size_percent, voice_font_size};

pub(super) const STYLE_KEY: &str = "lyrics.style";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Original,
    Reading,
    Romanized,
    Translation,
}

impl Layer {
    pub fn minimum(self) -> u16 {
        match self {
            Self::Original => 50,
            _ => 25,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct TextStyle {
    pub scale: Option<u16>,
    pub bold: bool,
    pub italic: bool,
    pub roomy: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Styles {
    original: TextStyle,
    reading: TextStyle,
    romanized: TextStyle,
    translation: TextStyle,
}

impl Styles {
    pub fn get_mut(&mut self, layer: Layer) -> &mut TextStyle {
        match layer {
            Layer::Original => &mut self.original,
            Layer::Reading => &mut self.reading,
            Layer::Romanized => &mut self.romanized,
            Layer::Translation => &mut self.translation,
        }
    }

    pub fn get(mut self, layer: Layer) -> TextStyle {
        *self.get_mut(layer)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Typography {
    pub root: u8,
    pub styles: Styles,
    legacy: u8,
    legacy_scale: Option<u16>,
}

impl Typography {
    pub fn read(settings: &SettingsSlice) -> Self {
        let legacy_scale = settings.ui::<u16>("lyrics.scale").filter(|n| (50..=300).contains(n));
        let mut styles = settings.ui::<Styles>(STYLE_KEY).unwrap_or_else(|| {
            let shared = TextStyle {
                bold: settings.ui("lyrics.bold").unwrap_or(false),
                italic: settings.ui("lyrics.italic").unwrap_or(false),
                ..TextStyle::default()
            };
            Styles {
                original: TextStyle {
                    scale: legacy_scale,
                    roomy: settings.ui("lyrics.roomy").unwrap_or(false),
                    ..shared
                },
                reading: shared,
                romanized: shared,
                translation: shared,
            }
        });
        for layer in [Layer::Original, Layer::Reading, Layer::Romanized, Layer::Translation] {
            let style = styles.get_mut(layer);
            style.scale = style.scale.filter(|n| (layer.minimum()..=300).contains(n));
        }
        Self {
            root: settings
                .ui::<u8>("font.size")
                .unwrap_or(au_ui_kit::ROOT_FONT_SIZE)
                .clamp(8, 24),
            styles,
            legacy: size_percent(settings),
            legacy_scale,
        }
    }

    pub fn reset(&mut self) {
        self.styles = Styles::default();
        self.legacy = 100;
        self.legacy_scale = None;
    }

    fn pixels(self, scale: u16) -> f32 {
        f32::from(self.root) * f32::from(scale) / 100.
    }

    pub fn resolve(self, width: f32, standalone: bool, active: bool, voice: Voice) -> (LyricFont, AnnotationStyles) {
        let baseline = self.legacy_scale.map_or_else(
            || {
                let (idle, sung) = font_sizes(width, standalone);
                (if active { sung } else { idle }) * (f32::from(self.legacy) / 100.)
            },
            |scale| self.pixels(scale),
        );
        let size = voice_font_size(baseline, voice);
        let defaults = AnnotationStyles::scaled(size, false, false);
        let font = |style: TextStyle, fallback| LyricFont {
            size: style
                .scale
                .map_or(fallback, |scale| px(voice_font_size(self.pixels(scale), voice))),
            bold: style.bold,
            italic: style.italic,
            roomy: style.roomy,
        };
        let styles = self.styles;
        (
            font(styles.original, px(size)),
            AnnotationStyles {
                reading: font(styles.reading, defaults.reading.size),
                romanized: font(styles.romanized, defaults.romanized.size),
                translation: font(styles.translation, defaults.translation.size),
            },
        )
    }

    pub fn sizes(self, layer: Layer, width: f32, standalone: bool) -> (f32, f32) {
        let size = |active| {
            let (main, extra) = self.resolve(width, standalone, active, Voice::Main);
            f32::from(match layer {
                Layer::Original => main.size,
                Layer::Reading => extra.reading.size,
                Layer::Romanized => extra.romanized.size,
                Layer::Translation => extra.translation.size,
            })
        };
        (size(false), size(true))
    }

    pub fn gap(self, width: f32, standalone: bool) -> f32 {
        line_gap(standalone, width) * if self.styles.original.roomy { 1.6 } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use au_contracts::engine::SettingKey;
    use serde_json::json;

    use super::*;

    #[test]
    fn legacy_faces_and_proportions_survive_independent_edits_and_reload() {
        let mut settings = SettingsSlice {
            values: Arc::new(
                [
                    (SettingKey::Ui("font.size".into()), json!(16)),
                    (SettingKey::Ui("lyrics.scale".into()), json!(200)),
                    (SettingKey::Ui("lyrics.bold".into()), json!(true)),
                    (SettingKey::Ui("lyrics.italic".into()), json!(true)),
                    (SettingKey::Ui("lyrics.roomy".into()), json!(true)),
                ]
                .into(),
            ),
            ..SettingsSlice::default()
        };
        let mut typography = Typography::read(&settings);
        let (main, old) = typography.resolve(640., true, false, Voice::Main);
        assert_eq!(main.size, px(32.));
        assert!(main.bold && main.italic && main.roomy);
        assert_eq!(old, AnnotationStyles::scaled(32., true, true));
        typography.styles.original.scale = Some(100);
        typography.styles.original.italic = false;
        typography.styles.romanized.scale = Some(125);
        typography.styles.translation.bold = false;
        typography.styles.translation.scale = Some(301);
        Arc::make_mut(&mut settings.values).insert(SettingKey::Ui(STYLE_KEY.into()), json!(typography.styles));
        let (main, extra) = Typography::read(&settings).resolve(420., false, true, Voice::Main);
        assert_eq!(main.size, px(16.));
        assert!(!main.italic);
        assert_eq!(extra.reading, old.reading);
        assert_eq!(extra.romanized.size, px(20.));
        assert!(extra.romanized.bold && extra.romanized.italic);
        assert!(!extra.translation.bold && extra.translation.italic);
        assert_eq!(extra.translation.size, old.translation.size);
    }
}
