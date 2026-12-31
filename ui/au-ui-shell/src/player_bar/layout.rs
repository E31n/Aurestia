//! The remembered layout of the bottom player strip (`ui.player-bar`).

use au_contracts::engine::{SettingKey, SettingsSlice};
use serde::{Deserialize, Serialize};
use serde_json::Value;

// Widths include the thumb overhang so the output button cannot cover it.
pub(super) const EXTRA_GAP: f32 = 6.;
pub(super) const EXTRA_BUTTON: f32 = 30.;
pub(super) const VOLUME_TRACK: f32 = 96.;
pub(super) const VOLUME_GAP: f32 = 8.;
pub(super) const VOLUME_MUTE: f32 = 28.;

/// Key suffix under `SettingKey::Ui`.
pub(super) const SETTING: &str = "player-bar";
const BUTTONS_VERSION: u64 = 2;

/// Visual arrangement of the desktop player strip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum BarStyle {
    #[default]
    Classic,
    Line,
    Compact,
    Floating,
}

impl BarStyle {
    pub(super) const ALL: [Self; 4] = [Self::Classic, Self::Line, Self::Compact, Self::Floating];

    pub(super) fn from_key(key: &str) -> Option<Self> {
        match key {
            "classic" => Some(Self::Classic),
            "line" => Some(Self::Line),
            "compact" => Some(Self::Compact),
            "floating" => Some(Self::Floating),
            _ => None,
        }
    }

    pub(super) const fn label_key(self) -> &'static str {
        match self {
            Self::Classic => "bar.style-classic",
            Self::Line => "bar.style-line",
            Self::Compact => "bar.style-compact",
            Self::Floating => "bar.style-floating",
        }
    }

    pub(super) const fn height(self) -> f32 {
        match self {
            Self::Classic | Self::Floating => 92.0,
            Self::Line => 68.0,
            Self::Compact => 52.0,
        }
    }

    pub(super) const fn cover_size(self) -> f32 {
        match self {
            Self::Classic | Self::Line | Self::Floating => 48.0,
            Self::Compact => 36.0,
        }
    }

    pub(super) const fn cover_radius(self) -> f32 {
        match self {
            Self::Classic | Self::Line | Self::Floating => 8.0,
            Self::Compact => 6.0,
        }
    }
}

/// Optional controls the user can show or hide on the player strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum BarButton {
    Shuffle,
    Repeat,
    Like,
    Volume,
    Output,
    Queue,
    Lyrics,
    Visualizer,
    Speed,
    Sleep,
    Mini,
}

impl BarButton {
    pub(super) const ALL: [Self; 11] = [
        Self::Shuffle,
        Self::Repeat,
        Self::Like,
        Self::Volume,
        Self::Output,
        Self::Queue,
        Self::Lyrics,
        Self::Visualizer,
        Self::Speed,
        Self::Sleep,
        Self::Mini,
    ];

    pub(super) const DEFAULT: [Self; 8] = [
        Self::Shuffle,
        Self::Repeat,
        Self::Like,
        Self::Volume,
        Self::Output,
        Self::Queue,
        Self::Lyrics,
        Self::Visualizer,
    ];

    pub(super) const EXTRAS: [Self; 8] = [
        Self::Volume,
        Self::Output,
        Self::Queue,
        Self::Lyrics,
        Self::Visualizer,
        Self::Speed,
        Self::Sleep,
        Self::Mini,
    ];

    pub(super) fn from_key(key: &str) -> Option<Self> {
        match key {
            "shuffle" => Some(Self::Shuffle),
            "repeat" => Some(Self::Repeat),
            "like" => Some(Self::Like),
            "volume" => Some(Self::Volume),
            "output" => Some(Self::Output),
            "queue" => Some(Self::Queue),
            "lyrics" => Some(Self::Lyrics),
            "visualizer" => Some(Self::Visualizer),
            "speed" => Some(Self::Speed),
            "sleep" => Some(Self::Sleep),
            "mini" => Some(Self::Mini),
            _ => None,
        }
    }

    pub(super) const fn label_key(self) -> &'static str {
        match self {
            Self::Shuffle => "bar.shuffle",
            Self::Repeat => "bar.repeat",
            Self::Like => "bar.like",
            Self::Volume => "bar.volume",
            Self::Output => "bar.output",
            Self::Queue => "bar.queue",
            Self::Lyrics => "bar.lyrics",
            Self::Visualizer => "bar.visualizer",
            Self::Speed => "bar.speed",
            Self::Sleep => "bar.sleep",
            Self::Mini => "bar.mini",
        }
    }

    /// Estimated width inside the right zone, including its trailing gap.
    pub(super) const fn extra_width(self) -> f32 {
        match self {
            Self::Volume => VOLUME_MUTE + VOLUME_GAP + VOLUME_TRACK + VOLUME_GAP + EXTRA_GAP,
            _ => EXTRA_BUTTON + EXTRA_GAP,
        }
    }
}

/// Persisted settings for the player strip.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct BarLayout {
    pub(super) style: BarStyle,
    pub(super) remaining: bool,
    pub(super) buttons: Vec<BarButton>,
}

impl Default for BarLayout {
    fn default() -> Self {
        Self {
            style: BarStyle::Classic,
            remaining: false,
            buttons: BarButton::DEFAULT.to_vec(),
        }
    }
}

impl BarLayout {
    /// Reads `ui.player-bar` from a settings slice, repairing missing or wrong fields to defaults.
    pub(super) fn from_settings(settings: &SettingsSlice) -> Self {
        let key = SettingKey::Ui(SETTING.to_owned());
        settings.values.get(&key).map(Self::from_value).unwrap_or_default()
    }

    /// Reads any JSON value into a valid layout. Missing or wrong fields take their defaults and unknown button names
    /// are skipped.
    pub(super) fn from_value(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        let style = object
            .get("style")
            .and_then(Value::as_str)
            .and_then(BarStyle::from_key)
            .unwrap_or_default();
        let remaining = object.get("remaining").and_then(Value::as_bool).unwrap_or(false);
        let buttons = match object.get("buttons").and_then(Value::as_array) {
            Some(items) => {
                let mut seen = Vec::with_capacity(items.len());
                for item in items {
                    if let Some(button) = item.as_str().and_then(BarButton::from_key)
                        && !seen.contains(&button)
                    {
                        seen.push(button);
                    }
                }
                seen
            }
            None => BarButton::DEFAULT.to_vec(),
        };
        let mut layout = Self {
            style,
            remaining,
            buttons,
        };
        // Older button lists predate the Visualizer default. Once saved, omissions are intentional.
        if object.get("buttons_version").and_then(Value::as_u64).unwrap_or(1) < BUTTONS_VERSION
            && !layout.shows(BarButton::Visualizer)
        {
            layout.toggle_button(BarButton::Visualizer);
        }
        layout
    }

    pub(super) fn shows(&self, button: BarButton) -> bool {
        self.buttons.contains(&button)
    }

    pub(super) fn toggle_button(&mut self, button: BarButton) {
        if let Some(index) = self.buttons.iter().position(|item| *item == button) {
            self.buttons.remove(index);
            return;
        }
        let target_order = BarButton::ALL.iter().position(|item| *item == button);
        let insert_at = self
            .buttons
            .iter()
            .position(|existing| BarButton::ALL.iter().position(|item| item == existing) > target_order)
            .unwrap_or(self.buttons.len());
        self.buttons.insert(insert_at, button);
    }

    pub(super) fn to_value(&self) -> Option<Value> {
        let mut value = serde_json::to_value(self).ok()?;
        value["buttons_version"] = BUTTONS_VERSION.into();
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn bar_layout_is_read_and_repaired() {
        let default = BarLayout::default();
        assert_eq!(BarLayout::from_value(&Value::Null), default);
        assert_eq!(BarLayout::from_value(&json!("not-an-object")), default);
        assert_eq!(BarLayout::from_value(&json!([1, 2, 3])), default);
        assert_eq!(BarLayout::from_value(&json!({})), default);

        let wrong = json!({
            "style": "futuristic",
            "floating": "yes",
            "tint": 42,
            "remaining": null,
            "buttons": ["like", "unknown", 99, "like", "mini", "bad"]
        });
        let repaired = BarLayout::from_value(&wrong);
        assert_eq!(repaired.style, BarStyle::Classic);
        assert!(!repaired.remaining);
        assert_eq!(
            repaired.buttons,
            vec![BarButton::Like, BarButton::Visualizer, BarButton::Mini]
        );

        let empty_buttons = BarLayout::from_value(&json!({ "buttons_version": BUTTONS_VERSION, "buttons": [] }));
        assert!(empty_buttons.buttons.is_empty());

        let custom = BarLayout {
            style: BarStyle::Floating,
            remaining: true,
            buttons: BarButton::ALL.to_vec(),
        };
        let encoded = custom.to_value().expect("bar layout serializes");
        assert_eq!(encoded["style"], "floating");
        assert!(encoded.get("floating").is_none());
        assert!(encoded.get("tint").is_none());
        assert_eq!(encoded["remaining"], true);
        let decoded = BarLayout::from_value(&encoded);
        assert_eq!(decoded, custom);
        assert_eq!(decoded.to_value(), Some(encoded));
    }

    #[test]
    fn legacy_layouts_gain_visualizer_once_and_ignore_old_appearance_flags() {
        let mut layout = BarLayout::from_value(&json!({
            "floating": true, "tint": true, "buttons": ["lyrics", "speed"]
        }));
        assert_eq!(layout.style, BarStyle::Classic);
        assert_eq!(
            layout.buttons,
            [BarButton::Lyrics, BarButton::Visualizer, BarButton::Speed]
        );
        layout.toggle_button(BarButton::Visualizer);
        let saved = layout.to_value().expect("bar layout serializes");
        assert!(saved.get("tint").is_none());
        assert_eq!(
            BarLayout::from_value(&saved).buttons,
            [BarButton::Lyrics, BarButton::Speed]
        );
    }
}
