//! Saved preferences for the visualiser page, stored under one `SettingKey::Ui("visualizer")` JSON object.

use au_contracts::engine::{EngineApi, Intent, SettingKey, SettingsIntent};
use au_ui_kit::UiCx;
use au_ui_kit::visualizer::Kind;
use serde::{Deserialize, Serialize};

pub(super) const KEY: &str = "visualizer";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Sensitivity {
    Calm,
    #[default]
    Normal,
    Strong,
}

impl Sensitivity {
    pub(super) const ALL: [Self; 3] = [Self::Calm, Self::Normal, Self::Strong];

    pub(super) fn gain(self) -> f32 {
        match self {
            Self::Calm => 0.7,
            Self::Normal => 1.0,
            Self::Strong => 1.45,
        }
    }

    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Calm => "visualizer.sensitivity-calm",
            Self::Normal => "visualizer.sensitivity-normal",
            Self::Strong => "visualizer.sensitivity-strong",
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
    pub(super) const ALL: [Self; 3] = [Self::Few, Self::Normal, Self::Many];

    pub(super) fn bars(self) -> u8 {
        match self {
            Self::Few => 32,
            Self::Normal => 64,
            Self::Many => 96,
        }
    }

    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Few => "visualizer.bars-few",
            Self::Normal => "visualizer.bars-normal",
            Self::Many => "visualizer.bars-many",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Prefs {
    pub(super) style: String,
    pub(super) info: bool,
    pub(super) lyrics: bool,
    pub(super) sensitivity: Sensitivity,
    pub(super) density: Density,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            style: Kind::default().name().to_owned(),
            info: true,
            lyrics: true,
            sensitivity: Sensitivity::default(),
            density: Density::default(),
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
