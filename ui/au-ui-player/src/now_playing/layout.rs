//! Which side panel is open on the Now Playing page, and what the user chose under Customise.

use std::collections::BTreeSet;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use gpui_kit::Context;
use serde::{Deserialize, Serialize};

use super::NowPlaying;

/// The setting that keeps the Now Playing choices: `ui.now-playing`.
pub(super) const SETTING: &str = "now-playing";

/// The optional panel that opens beside the cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Panel {
    #[default]
    None,
    Lyrics,
    Queue,
    Visualizer,
}

impl Panel {
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::None => "now-playing-panel-none",
            Self::Lyrics => "now-playing-lyrics",
            Self::Queue => "now-playing-queue",
            Self::Visualizer => "now-playing-visualizer-panel",
        }
    }

    pub(super) fn title_key(self) -> &'static str {
        match self {
            Self::Queue => "now_playing.queue",
            Self::Visualizer => "now_playing.visualiser-panel",
            _ => "now_playing.lyrics",
        }
    }
}

/// Whether the page shows the shared blurred cover behind `veil` or stays plain `background`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum BackgroundMode {
    #[default]
    Blurred,
    Plain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum SeekStyle {
    #[default]
    Waveform,
    Wave,
    Line,
}

/// One part of the page people can show or hide under Customise.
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

    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Cover => "now_playing.element-cover",
            Self::Title => "now_playing.element-title",
            Self::Artist => "now_playing.element-artist",
            Self::Seek => "now_playing.element-seek",
            Self::Transport => "now_playing.element-transport",
            Self::Nerds => "now_playing.element-nerds",
        }
    }
}

/// What the page remembers under [`SETTING`]. Missing parts take their calm defaults.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Config {
    pub(super) panel: Panel,
    /// Kept so settings saved by the older five-layout page open the right panel.
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<String>,
    pub(super) hidden: BTreeSet<Hidden>,
    pub(super) show_quality: bool,
    pub(super) show_visualiser: bool,
    pub(super) cover_small: bool,
    pub(super) stacked: bool,
    pub(super) background: BackgroundMode,
    pub(super) seek_look: SeekStyle,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            panel: Panel::default(),
            layout: None,
            hidden: BTreeSet::new(),
            show_quality: false,
            show_visualiser: true,
            cover_small: false,
            stacked: false,
            background: BackgroundMode::default(),
            seek_look: SeekStyle::default(),
        }
    }
}

impl Config {
    pub(super) fn resolved_panel(&self) -> Panel {
        if self.panel != Panel::None {
            return self.panel;
        }
        match self.layout.as_deref() {
            Some("lyrics") => Panel::Lyrics,
            Some("queue") => Panel::Queue,
            _ => Panel::None,
        }
    }

    /// Normalises a loaded config so the legacy `layout` field is folded into `panel`.
    pub(super) fn normalised(mut self) -> Self {
        let panel = self.resolved_panel();
        self.panel = panel;
        self.layout = None;
        self
    }
}

impl NowPlaying {
    pub(super) fn toggle_audio(&mut self, cx: &mut Context<Self>) {
        self.audio_open = !self.audio_open;
        self.audio_details = false;
        cx.notify();
    }

    pub(super) fn set_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        if self.audio_open {
            self.toggle_audio(cx);
        }
        if self.config.panel == panel {
            return;
        }
        self.config.panel = panel;
        self.config.layout = None;
        self.save_config();
        cx.notify();
    }

    pub(super) fn toggle_panel(&mut self, panel: Panel, cx: &mut Context<Self>) {
        let next = if !self.audio_open && self.config.panel == panel {
            Panel::None
        } else {
            panel
        };
        self.set_panel(next, cx);
    }

    pub(super) fn set_hidden(&mut self, element: Hidden, hidden: bool, cx: &mut Context<Self>) {
        let changed = if hidden {
            self.config.hidden.insert(element)
        } else {
            self.config.hidden.remove(&element)
        };
        if !changed {
            return;
        }
        self.save_config();
        cx.notify();
    }

    pub(super) fn set_show_quality(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.config.show_quality == show {
            return;
        }
        self.config.show_quality = show;
        self.save_config();
        cx.notify();
    }

    pub(super) fn set_show_visualiser(&mut self, show: bool, cx: &mut Context<Self>) {
        if self.config.show_visualiser == show {
            return;
        }
        self.config.show_visualiser = show;
        self.save_config();
        cx.notify();
    }

    pub(super) fn set_stacked(&mut self, stacked: bool, cx: &mut Context<Self>) {
        self.config.stacked = stacked;
        self.save_config();
        cx.notify();
    }

    pub(super) fn set_cover_small(&mut self, small: bool, cx: &mut Context<Self>) {
        if self.config.cover_small == small {
            return;
        }
        self.config.cover_small = small;
        self.save_config();
        cx.notify();
    }

    pub(super) fn set_seek_look(&mut self, look: SeekStyle, cx: &mut Context<Self>) {
        if self.config.seek_look == look {
            return;
        }
        self.config.seek_look = look;
        self.save_config();
        cx.notify();
    }

    pub(super) fn set_background(&mut self, background: BackgroundMode, cx: &mut Context<Self>) {
        if self.config.background == background {
            return;
        }
        self.config.background = background;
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
