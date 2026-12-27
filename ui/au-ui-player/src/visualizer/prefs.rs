//! Saved preferences for the visualiser page, stored under one `SettingKey::Ui("visualizer")` JSON object.

use std::collections::BTreeMap;

use au_contracts::engine::{EngineApi, Intent, SettingKey, SettingsIntent};
use au_contracts::widget::SpectrumLook;
use au_ui_kit::UiCx;
use au_ui_kit::visualizer::Kind;
use serde::{Deserialize, Serialize};

pub(super) const KEY: &str = "visualizer";

pub(super) const DEFAULT_ART_GAP: u16 = 35;

fn default_art_gap() -> u16 {
    DEFAULT_ART_GAP
}

fn is_default_art_gap(gap: &u16) -> bool {
    *gap == DEFAULT_ART_GAP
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
    /// Rotate the ring and burst rays slowly while playing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub(super) rotate: bool,
    /// Gap between album art and ring/burst bars: 0 (snug) to 100 (wide).
    #[serde(default = "default_art_gap", skip_serializing_if = "is_default_art_gap")]
    pub(super) art_gap: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Prefs {
    pub(super) style: String,
    pub(super) info: bool,
    pub(super) lyrics: bool,
    pub(super) blurred_background: bool,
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
            art_gap: DEFAULT_ART_GAP,
        }
    }

    pub(super) fn is_usual(&self, style: Kind) -> bool {
        !self.setups.contains_key(style.name())
    }

    /// `None`: as it was in the beginning.
    pub(super) fn set_up(&mut self, style: Kind, setup: Option<Setup>) {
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
