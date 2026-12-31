//! Player keys share the shortcut editor. The shell also uses the three panel
//! toggles to navigate to standalone pages outside Now Playing.
use crate::UiCx;
use gpui_kit::{App, Keystroke, KeystrokeEvent};

/// Popovers retained by another window or a cached page don't own this event.
pub fn in_popup(event: &KeystrokeEvent) -> bool {
    // The closed Select trigger keeps keyboard focus. Opening it moves focus
    // to its List, where movement and selection belong to the popup.
    event
        .context_stack
        .iter()
        .any(|context| context.contains("PopupMenu") || context.contains("PopoverContent") || context.contains("List"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Main,
    Lyrics,
    Queue,
    Visualizer,
    ToggleLyrics,
    ToggleQueue,
    ToggleVisualizer,
    OverlayLyrics,
    Bookmark,
    PreviousStyle,
    NextStyle,
    ChooseStyle,
    Options,
    Fullscreen,
    Information,
}

pub struct Binding {
    pub action: Action,
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static [&'static str],
}

macro_rules! binding {
    ($action:ident, $name:literal, $key:literal) => {
        Binding {
            action: Action::$action,
            id: concat!("player.", $name),
            title: concat!("shell.keys-", $name),
            keys: &[$key],
        }
    };
}

pub const BINDINGS: &[Binding] = &[
    binding!(Main, "main", "1"),
    binding!(Lyrics, "lyrics", "2"),
    binding!(Queue, "queue", "3"),
    binding!(Visualizer, "visualizer", "4"),
    binding!(ToggleLyrics, "toggle-lyrics", "l"),
    binding!(ToggleQueue, "toggle-queue", "q"),
    binding!(ToggleVisualizer, "toggle-visualizer", "v"),
    binding!(OverlayLyrics, "overlay-lyrics", "y"),
    binding!(Bookmark, "bookmark", "b"),
    binding!(PreviousStyle, "previous-style", "["),
    binding!(NextStyle, "next-style", "]"),
    binding!(ChooseStyle, "choose-style", "s"),
    binding!(Options, "options", "o"),
    binding!(Fullscreen, "fullscreen", "f"),
    binding!(Information, "information", "i"),
];

pub fn chord(stroke: &Keystroke, cx: &App) -> String {
    let mut stroke = stroke.clone();
    if stroke.key == " " || stroke.key_char.as_deref() == Some(" ") {
        stroke.key = "space".into();
    }
    stroke.unparse(cx.platform_info().os).to_lowercase()
}

/// Explicit assignments from an older installation take precedence over
/// shortcuts introduced by an update, including in the visualizer hints.
pub fn effective<'a>(binding: &Binding, saved: Option<&'a serde_json::Value>) -> &'a str {
    let Some(map) = saved.and_then(|value| value.as_object()) else {
        return binding.keys[0];
    };
    if let Some(key) = map.get(binding.id).and_then(|value| value.as_str()) {
        return key;
    }
    let key = binding.keys[0];
    if map.values().any(|v| v.as_str() == Some(key)) {
        ""
    } else {
        key
    }
}

pub fn action(ui: &UiCx, stroke: &Keystroke, cx: &App) -> Option<Action> {
    let key = chord(stroke, cx);
    let settings = ui.engine.slices().settings.borrow();
    let saved = settings
        .values
        .get(&au_contracts::engine::SettingKey::Ui("shortcuts".into()));
    BINDINGS
        .iter()
        .find_map(|binding| (effective(binding, saved) == key).then_some(binding.action))
}
