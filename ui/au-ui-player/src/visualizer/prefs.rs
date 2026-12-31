//! Saved preferences for the visualiser page, stored under one `SettingKey::Ui("visualizer")` JSON object.

use std::collections::BTreeMap;

use au_contracts::engine::{EngineApi, Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::widget::SpectrumLook;
use au_ui_kit::backdrop::ColorStyle;
use au_ui_kit::visualizer::Kind;
use au_ui_kit::{GRADIENT_SETTING, UiCx};
use serde::{Deserialize, Serialize};

pub(super) const KEY: &str = "visualizer";

pub(super) fn gradient(settings: &SettingsSlice) -> bool {
    settings.ui::<bool>(GRADIENT_SETTING).unwrap_or(true)
}

pub(super) fn save_gradient(engine: &dyn EngineApi, enabled: bool) {
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::Ui(GRADIENT_SETTING.into()),
        value: enabled.into(),
    }));
}

pub(super) const DEFAULT_ART_GAP: u16 = 35;

fn default_art_gap(style: Kind) -> u16 {
    if style == Kind::Halo { 0 } else { DEFAULT_ART_GAP }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// What was chosen before every style had a setup of its own. It is where a new setup begins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Sensitivity {
    Calm,
    #[default]
    Normal,
    Strong,
}

impl Sensitivity {
    fn percent(self) -> u16 {
        match self {
            Self::Calm => 70,
            Self::Normal => 100,
            Self::Strong => 145,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Density {
    Few,
    #[default]
    Normal,
    Many,
}

impl Density {
    fn bars(self) -> u8 {
        match self {
            Self::Few => 32,
            Self::Normal => 64,
            Self::Many => 96,
        }
    }
}

/// How one style was set up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Setup {
    pub(super) bars: u8,
    /// How strongly it answers to the music, in percent.
    pub(super) gain: u16,
    #[serde(default)]
    pub(super) look: SpectrumLook,
    /// Kept in the existing per-style format for older installations.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) rotate: bool,
    /// Gap between album art and ring/burst bars: 0 (snug) to 100 (wide).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) art_gap: Option<u16>,
}

impl Setup {
    pub(super) fn gap(&self, style: Kind) -> u16 {
        self.art_gap.unwrap_or_else(|| default_art_gap(style)).min(100)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Prefs {
    pub(super) style: String,
    pub(super) info: bool,
    pub(super) lyrics: bool,
    pub(super) blurred_background: bool,
    pub(super) color_style: ColorStyle,
    pub(super) watermark: bool,
    pub(super) keep_playback: bool,
    sensitivity: Sensitivity,
    density: Density,
    /// By the name of the style.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    setups: BTreeMap<String, Setup>,
}

impl Prefs {
    pub(super) fn setup(&self, style: Kind) -> Setup {
        self.setups.get(style.name()).cloned().unwrap_or_else(|| self.usual())
    }

    fn usual(&self) -> Setup {
        Setup {
            bars: self.density.bars(),
            gain: self.sensitivity.percent(),
            look: SpectrumLook::default(),
            rotate: false,
            art_gap: None,
        }
    }

    pub(super) fn is_usual(&self, style: Kind) -> bool {
        !self.setups.contains_key(style.name())
    }

    /// Ring, Spokes and Halo share the same switch. Burst keeps its own setting.
    fn rotation(&mut self, rotate: bool) {
        for style in [Kind::Ring, Kind::Spokes, Kind::Halo] {
            let mut setup = self.setup(style);
            setup.rotate = rotate;
            self.store(style, Some(setup));
        }
    }

    /// Resetting a radial style also resets its shared switch.
    pub(super) fn set_up(&mut self, style: Kind, setup: Option<Setup>) {
        if matches!(style, Kind::Ring | Kind::Spokes | Kind::Halo) {
            let rotate = setup.as_ref().is_some_and(|s| s.rotate);
            if self.setup(style).rotate != rotate {
                self.rotation(rotate);
            }
        }
        self.store(style, setup);
    }

    fn store(&mut self, style: Kind, setup: Option<Setup>) {
        let mut setup = setup;
        if let Some(value) = &mut setup
            && value.gap(style) == default_art_gap(style)
        {
            value.art_gap = None;
        }
        match setup.filter(|setup| *setup != self.usual()) {
            Some(setup) => self.setups.insert(style.name().to_owned(), setup),
            None => self.setups.remove(style.name()),
        };
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            style: Kind::default().name().to_owned(),
            info: true,
            lyrics: true,
            blurred_background: true,
            color_style: ColorStyle::Tonal,
            watermark: true,
            keep_playback: false,
            sensitivity: Sensitivity::default(),
            density: Density::default(),
            setups: BTreeMap::new(),
        }
    }
}

/// Read saved preferences. A style named by the route wins without overwriting what is saved.
pub(super) fn load(ui: &UiCx, route_style: Option<&str>) -> (Kind, Prefs) {
    let mut prefs = ui
        .engine
        .slices()
        .settings
        .borrow()
        .ui::<Prefs>(KEY)
        .unwrap_or_default();
    let saved_style = Kind::named(&prefs.style).unwrap_or_default();
    // Migrate per-style preferences using the saved view as the tie breaker.
    let radial = [Kind::Ring, Kind::Spokes, Kind::Halo];
    let chosen = if radial.contains(&saved_style) && !prefs.is_usual(saved_style) {
        prefs.setup(saved_style).rotate
    } else {
        radial.into_iter().any(|kind| prefs.setup(kind).rotate)
    };
    prefs.rotation(chosen);
    let style = route_style.and_then(Kind::named).unwrap_or(saved_style);
    prefs.style = style.name().to_owned();
    (style, prefs)
}

pub(super) fn save(engine: &dyn EngineApi, prefs: &Prefs) {
    if let Ok(value) = serde_json::to_value(prefs) {
        engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(KEY.into()),
            value,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_gap_fits_halo_and_explicit_gaps_survive_round_trip() {
        let prefs: Prefs = serde_json::from_value(serde_json::json!({
            "setups": { "halo": { "gain": 110, "bars": 48 } }
        }))
        .expect("Android or legacy setup");
        assert_eq!(prefs.setup(Kind::Halo).gap(Kind::Halo), 0);
        assert_eq!(prefs.setup(Kind::Ring).gap(Kind::Ring), 35);
        let mut prefs = prefs;
        let mut halo = prefs.setup(Kind::Halo);
        halo.art_gap = Some(35);
        prefs.set_up(Kind::Halo, Some(halo));
        let saved = serde_json::to_value(prefs).expect("write the gap");
        assert_eq!(saved["setups"]["halo"]["artGap"], 35);
    }

    #[test]
    fn one_rotation_choice_keeps_individual_style_settings() {
        let mut prefs = Prefs::default();
        let mut spokes = prefs.setup(Kind::Spokes);
        assert!(!spokes.rotate);
        spokes.gain = 140;
        prefs.set_up(Kind::Spokes, Some(spokes));
        let mut ring = prefs.setup(Kind::Ring);
        ring.rotate = true;
        prefs.set_up(Kind::Ring, Some(ring));
        assert!(prefs.setup(Kind::Halo).rotate && prefs.setup(Kind::Spokes).rotate);
        assert!(!prefs.setup(Kind::Burst).rotate);
        prefs.set_up(Kind::Halo, None);
        assert!(!prefs.setup(Kind::Ring).rotate);
        assert_eq!(prefs.setup(Kind::Spokes).gain, 140);
    }
}
