//! Which Now Playing layout is shown, and which of its parts somebody hid.

use std::collections::BTreeSet;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use gpui_kit::Context;
use serde::{Deserialize, Serialize};

use super::NowPlaying;

/// The setting that keeps it: `ui.now-playing`.
pub(super) const SETTING: &str = "now-playing";

/// The five ways the page can look, in the order of their keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Layout {
    #[default]
    Focus,
    Lyrics,
    Queue,
    Stage,
    Poster,
}

impl Layout {
    pub(super) const ALL: [Self; 5] = [Self::Focus, Self::Lyrics, Self::Queue, Self::Stage, Self::Poster];

    pub(super) fn index(self) -> usize {
        Self::ALL.iter().position(|layout| *layout == self).unwrap_or(0)
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Focus => "now-playing-focus",
            Self::Lyrics => "now-playing-lyrics",
            Self::Queue => "now-playing-queue",
            Self::Stage => "now-playing-stage",
            Self::Poster => "now-playing-poster",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Focus => "now_playing.layout-focus",
            Self::Lyrics => "now_playing.layout-lyrics",
            Self::Queue => "now_playing.layout-queue",
            Self::Stage => "now_playing.layout-stage",
            Self::Poster => "now_playing.layout-poster",
        }
    }
}

/// One part of the page people can hide in any layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Hidden {
    Cover,
    Title,
    Artist,
    Seek,
    Transport,
    Nerds,
}

impl Hidden {
    pub(super) const ALL: [Self; 6] = [
        Self::Cover,
        Self::Title,
        Self::Artist,
        Self::Seek,
        Self::Transport,
        Self::Nerds,
    ];

    pub(super) fn hide_key(self) -> &'static str {
        match self {
            Self::Cover => "now_playing.hide-cover",
            Self::Title => "now_playing.hide-title",
            Self::Artist => "now_playing.hide-artist",
            Self::Seek => "now_playing.hide-seek",
            Self::Transport => "now_playing.hide-transport",
            Self::Nerds => "now_playing.hide-nerds",
        }
    }

    pub(super) fn show_key(self) -> &'static str {
        match self {
            Self::Cover => "now_playing.show-cover",
            Self::Title => "now_playing.show-title",
            Self::Artist => "now_playing.show-artist",
            Self::Seek => "now_playing.show-seek",
            Self::Transport => "now_playing.show-transport",
            Self::Nerds => "now_playing.show-nerds",
        }
    }
}

/// What the page remembers under [`SETTING`]. Missing parts are their defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Config {
    pub(super) layout: Layout,
    pub(super) hidden: BTreeSet<Hidden>,
}

impl NowPlaying {
    pub(super) fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.config.layout == layout {
            return;
        }
        self.config.layout = layout;
        self.save_config();
        cx.notify();
    }

    pub(super) fn toggle_hidden(&mut self, element: Hidden, cx: &mut Context<Self>) {
        if !self.config.hidden.remove(&element) {
            self.config.hidden.insert(element);
        }
        self.save_config();
        cx.notify();
    }

    fn save_config(&self) {
        let Ok(value) = serde_json::to_value(&self.config) else {
            tracing::warn!("the Now Playing settings cannot be saved");
            return;
        };
        self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(SETTING.to_owned()),
            value,
        }));
    }
}
