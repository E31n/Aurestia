//! Page-specific keys are editable alongside global commands, but run only
//! in a player that owns the corresponding panel.
use crate::UiCx;
use gpui_kit::{App, Keystroke};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Main,
    Lyrics,
    Queue,
    Visualizer,
    ToggleLyrics,
    ToggleQueue,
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

pub fn action(ui: &UiCx, stroke: &Keystroke, cx: &App) -> Option<Action> {
    let key = chord(stroke, cx);
    let settings = ui.engine.slices().settings.borrow();
    let saved = settings
        .values
        .get(&au_contracts::engine::SettingKey::Ui("shortcuts".into()));
    BINDINGS.iter().find_map(|binding| {
        let chosen = saved.and_then(|map| map.get(binding.id)).and_then(|v| v.as_str());
        (chosen.unwrap_or(binding.keys[0]) == key).then_some(binding.action)
    })
}
