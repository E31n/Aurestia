//! The saved map only holds changes. Newly registered shortcuts pick up their defaults.

use std::collections::BTreeMap;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::{Registry, UiCx, t};
use gpui_kit::{App, Keystroke, SharedString};
use serde_json::json;

pub(crate) const PALETTE: &str = "shell.palette";
pub(crate) const HELP: &str = "shell.shortcuts";
const PRESET: &str = "shortcuts.preset";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Preset {
    Normal,
    Vim,
}

impl Preset {
    fn defaults(self, entry: Shortcut) -> &'static [&'static str] {
        match (self, entry.id) {
            (Self::Vim, "next") => &["n"],
            (Self::Vim, "previous") => &["shift-n"],
            (Self::Vim, "volume-down") => &["j", "shift-left", "shift-down"],
            (Self::Vim, "volume-up") => &["k", "shift-right", "shift-up"],
            (Self::Vim, "search") => &["/", "ctrl-f"],
            _ => entry.defaults,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Group {
    Navigation,
    Playback,
    Panels,
    Other,
}

impl Group {
    pub fn title(self) -> SharedString {
        match self {
            Self::Navigation => t!("settings.shortcuts.navigation"),
            Self::Playback => t!("settings.shortcuts.playback"),
            Self::Panels => t!("settings.shortcuts.panels"),
            Self::Other => t!("settings.shortcuts.other"),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Shortcut {
    pub id: &'static str,
    pub title: &'static str,
    pub group: Group,
    defaults: &'static [&'static str],
}

// These two actions need the window that received the keystroke. Registry commands only get App.
pub(crate) fn shortcuts(reg: &Registry) -> impl Iterator<Item = Shortcut> {
    [
        Shortcut {
            id: PALETTE,
            title: "palette.title",
            group: Group::Navigation,
            defaults: &["ctrl-k"],
        },
        Shortcut {
            id: HELP,
            title: "palette.help",
            group: Group::Navigation,
            defaults: &["ctrl-/"],
        },
    ]
    .into_iter()
    .chain(reg.commands().iter().map(|command| Shortcut {
        id: command.id,
        title: command.title,
        group: match command.section {
            "player" => Group::Playback,
            "navigation" => Group::Navigation,
            _ => Group::Other,
        },
        defaults: command.keys,
    }))
    .chain(au_ui_kit::player_keys::BINDINGS.iter().map(|binding| Shortcut {
        id: binding.id,
        title: binding.title,
        group: Group::Panels,
        defaults: binding.keys,
    }))
}

pub(super) fn chord(stroke: &Keystroke, cx: &App) -> String {
    au_ui_kit::player_keys::chord(stroke, cx)
}

fn display(key: &str) -> String {
    let mut parts = Vec::new();
    let mut rest = key;
    while let Some((modifier, tail)) = rest.split_once('-') {
        if modifier.is_empty() {
            break;
        }
        parts.push(capitalize(modifier));
        rest = tail;
    }
    parts.push(capitalize(rest));
    parts.join("+")
}

fn capitalize(part: &str) -> String {
    let mut chars = part.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Bindings {
    pub preset: Preset,
    overrides: BTreeMap<String, String>,
}

impl Bindings {
    pub fn load(ui: &UiCx) -> Self {
        let settings = ui.engine.slices().settings.borrow();
        Self {
            preset: match settings.ui::<String>(PRESET).as_deref() {
                Some("vim") => Preset::Vim,
                _ => Preset::Normal,
            },
            overrides: settings.ui("shortcuts").unwrap_or_default(),
        }
    }

    // A preset supplies defaults only. Keep every explicit assignment and
    // unassignment, even when it shadows a key in the other preset.
    pub fn set_preset(&mut self, preset: Preset, ui: &UiCx) {
        let key = SettingKey::Ui(PRESET.into());
        ui.engine.dispatch(Intent::Settings(match preset {
            Preset::Normal => SettingsIntent::Reset { key },
            Preset::Vim => SettingsIntent::Set {
                key,
                value: json!("vim"),
            },
        }));
        self.preset = preset;
    }

    pub(super) fn keys(&self, entry: Shortcut) -> impl Iterator<Item = &str> {
        let saved = self.overrides.get(entry.id);
        let defaults: &[&str] = if saved.is_some() {
            &[]
        } else {
            self.preset.defaults(entry)
        };
        defaults
            .iter()
            .copied()
            .filter(|key| !self.overrides.values().any(|assignment| assignment.as_str() == *key))
            .chain(saved.map(String::as_str).filter(|key| !key.is_empty()))
    }

    pub fn label(&self, id: &str, reg: &Registry) -> String {
        shortcuts(reg)
            .find(|entry| entry.id == id)
            .map(|entry| self.labels(entry).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    }

    pub fn labels(&self, entry: Shortcut) -> impl Iterator<Item = String> {
        self.keys(entry).map(display)
    }

    pub fn changed(&self, id: &str) -> bool {
        self.overrides.contains_key(id)
    }

    pub fn edit(&mut self, id: &str, stroke: Option<&Keystroke>, ui: &UiCx, cx: &App) -> Result<(), SharedString> {
        let key = stroke.map(|stroke| chord(stroke, cx));
        let replacement = match key.as_deref() {
            Some("backspace") => Some(""),
            Some("delete") | None => None,
            key => key,
        };
        self.replace(id, replacement, ui, cx)
    }

    pub fn clear(&mut self, id: &str, ui: &UiCx, cx: &App) -> Result<(), SharedString> {
        self.replace(id, Some(""), ui, cx)
    }

    fn replace(&mut self, id: &str, replacement: Option<&str>, ui: &UiCx, cx: &App) -> Result<(), SharedString> {
        let reg = Registry::get(cx);
        let Some(entry) = shortcuts(reg).find(|entry| entry.id == id) else {
            return Err(t!("palette.unavailable"));
        };
        if matches!(
            replacement,
            Some("alt-left" | "alt-right" | "tab" | "shift-tab" | "enter" | "escape" | "-" | "=")
        ) {
            return Err(t!("palette.reserved"));
        }
        for other in shortcuts(reg).filter(|other| other.id != id) {
            let taken = |key: &str| self.keys(other).any(|bound| bound == key);
            let conflict = match replacement {
                None => self.preset.defaults(entry).iter().any(|key| taken(key)),
                Some("") => false,
                Some(key) => taken(key),
            };
            if conflict {
                return Err(t!("palette.conflict", command = t!(other.title).to_string()));
            }
        }
        let mut changes = self.overrides.clone();
        if let Some(key) = replacement {
            changes.insert(id.to_owned(), key.to_owned());
        } else {
            changes.remove(id);
        }
        let key = SettingKey::Ui("shortcuts".into());
        let intent = if changes.is_empty() {
            SettingsIntent::Reset { key }
        } else {
            let value = json!(changes);
            key.check(&value).map_err(|_| t!("palette.full"))?;
            SettingsIntent::Set { key, value }
        };
        ui.engine.dispatch(Intent::Settings(intent));
        self.overrides = changes;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_presets_assign_each_chord_once() {
        let mut registry = Registry::default();
        crate::register(&mut registry);
        for preset in [Preset::Normal, Preset::Vim] {
            let bindings = Bindings {
                preset,
                overrides: BTreeMap::new(),
            };
            let mut owners = BTreeMap::new();
            for entry in shortcuts(&registry) {
                for key in bindings.keys(entry) {
                    if let Some(previous) = owners.insert(key, entry.id) {
                        panic!("{key} is assigned to both {previous} and {}", entry.id);
                    }
                }
            }
            for (key, id) in [
                ("space", "play-pause"),
                ("ctrl-k", PALETTE),
                ("ctrl-/", HELP),
                ("l", "player.toggle-lyrics"),
                ("q", "player.toggle-queue"),
                ("v", "player.toggle-visualizer"),
                ("1", "player.main"),
                ("2", "player.lyrics"),
                ("3", "player.queue"),
                ("4", "player.visualizer"),
            ] {
                assert_eq!(owners.get(key), Some(&id));
            }
        }
    }
}
