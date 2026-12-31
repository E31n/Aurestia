//! Player keys share the shortcut editor. The shell also uses the three panel
//! toggles to navigate to standalone pages outside Now Playing.
use crate::UiCx;
use gpui_kit::{App, Keystroke, KeystrokeEvent};

/// Interceptors run before a focused widget can handle the key. Yield only
/// the widget's own keys so a slider left focused can still control playback.
pub fn control_owns_key(event: &KeystrokeEvent) -> bool {
    let stroke = &event.keystroke;
    let modifiers = stroke.modifiers;
    if modifiers.control || modifiers.platform || modifiers.alt {
        return false;
    }
    let key = stroke.key.as_str();
    let navigation = matches!(key, "left" | "right" | "up" | "down" | "home" | "end");
    let activate = matches!(key, "enter" | "space" | " ");
    event.context_stack.iter().any(|context| {
        if context.contains("Lyrics") {
            return activate
                || (!modifiers.modified() && matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown"));
        }
        if context.contains("Input") && context.get("mode").is_some_and(|mode| mode.as_str() == "range") {
            return navigation
                || matches!(key, "pageup" | "pagedown")
                || (context.contains("EqBand") && matches!(key, "delete" | "backspace"));
        }
        if context.contains("CoverGrid") {
            return navigation || (!modifiers.modified() && key == "enter");
        }
        if context.contains("LobbyEditor") {
            return activate || matches!(key, "left" | "right" | "up" | "down");
        }
        !modifiers.modified()
            && ((context.contains("AuPages") && (navigation || matches!(key, "pageup" | "pagedown")))
                || (context.contains("AuTabs") && (navigation || activate))
                || ((context.contains("AuButton") || context.contains("Popover")) && activate)
                || (context.contains("Select") && (activate || matches!(key, "up" | "down"))))
    })
}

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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{InputPreference, KeyContext};

    fn owns(context: &str, chord: &'static str) -> bool {
        control_owns_key(&KeystrokeEvent {
            keystroke: Keystroke::parse(chord).unwrap(),
            input_preference: InputPreference::KeyBindings,
            action: None,
            context_stack: vec![KeyContext::parse(context).unwrap()],
        })
    }

    #[test]
    fn movement_stays_local_but_transport_and_remapped_commands_still_work() {
        for context in ["Input mode=range", "Input mode=range EqBand", "AuTabs", "CoverGrid"] {
            for key in ["left", "right", "up", "down"] {
                assert!(owns(context, key), "{context} should keep {key}");
            }
            for key in ["ctrl-left", "alt-right", "m", "q"] {
                assert!(!owns(context, key), "{context} should pass {key}");
            }
        }
        assert!(owns("Input mode=range EqBand", "shift-right"));
        assert!(owns("CoverGrid", "shift-right"));
        assert!(owns("Input mode=range EqBand", "delete"));
        assert!(!owns("AuTabs", "shift-right"));
        assert!(!owns("Input mode=range", "space"));
        assert!(!owns("Lobby", "space"));
        for key in [
            "up",
            "down",
            "home",
            "end",
            "pageup",
            "pagedown",
            "enter",
            "space",
            "shift-enter",
            "shift-space",
        ] {
            assert!(owns("Lyrics", key));
        }
        for key in ["left", "right", "ctrl-up", "shift-down", "q"] {
            assert!(!owns("Lyrics", key));
        }
    }

    #[test]
    fn plain_activation_keys_reach_controls() {
        for context in ["AuButton", "AuTabs", "Select", "Popover"] {
            for key in ["space", "enter"] {
                assert!(owns(context, key));
            }
            assert!(!owns(context, "ctrl-space"));
        }
        assert!(!owns("AuButton", "left"));
        assert!(!owns("Popover", "down"));
    }

    #[test]
    fn lobby_editor_keeps_nudge_resize_and_activation_keys() {
        for key in ["left", "right", "shift-up", "shift-down", "space", "enter"] {
            assert!(owns("LobbyEditor", key), "{key}");
        }
        for key in ["alt-left", "ctrl-right", "m", "ctrl-k"] {
            assert!(!owns("LobbyEditor", key), "{key}");
        }
    }

    #[test]
    fn page_navigation_keeps_only_plain_movement_keys() {
        for key in ["left", "right", "up", "down", "home", "end", "pageup", "pagedown"] {
            assert!(owns("AuPages", key), "{key}");
        }
        for key in ["space", "enter", "shift-down", "ctrl-left", "alt-right", "q"] {
            assert!(!owns("AuPages", key), "{key}");
        }
    }
}
