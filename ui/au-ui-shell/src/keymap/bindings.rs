//! The saved map only holds changes. Newly registered shortcuts pick up their defaults.

use std::collections::BTreeMap;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::{Registry, UiCx, t};
use gpui_kit::{App, Keystroke, SharedString};
use serde_json::json;

pub(crate) const PALETTE: &str = "shell.palette";
pub(crate) const HELP: &str = "shell.shortcuts";

#[derive(Clone, Copy)]
pub(crate) struct Shortcut {
    pub id: &'static str,
    pub title: &'static str,
    defaults: &'static [&'static str],
}

// These two actions need the window that received the keystroke. Registry commands only get App.
pub(crate) fn shortcuts(reg: &Registry) -> impl Iterator<Item = Shortcut> {
    [
        Shortcut {
            id: PALETTE,
            title: "palette.title",
            defaults: &["ctrl-k"],
        },
        Shortcut {
            id: HELP,
            title: "palette.help",
            defaults: &["ctrl-/"],
        },
    ]
    .into_iter()
    .chain(reg.commands().iter().map(|command| Shortcut {
        id: command.id,
        title: command.title,
        defaults: command.keys,
    }))
    .chain(au_ui_kit::player_keys::BINDINGS.iter().map(|binding| Shortcut {
        id: binding.id,
        title: binding.title,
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
pub(crate) struct Bindings(BTreeMap<String, String>);

impl Bindings {
    pub fn load(ui: &UiCx) -> Self {
        let settings = ui.engine.slices().settings.borrow();
        Self(settings.ui("shortcuts").unwrap_or_default())
    }

    pub(super) fn keys(&self, entry: Shortcut) -> impl Iterator<Item = &str> {
        let saved = self.0.get(entry.id);
        let defaults: &[&str] = if saved.is_some() { &[] } else { entry.defaults };
        defaults
            .iter()
            .copied()
            .filter(|key| !self.0.values().any(|assignment| assignment.as_str() == *key))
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
        self.0.contains_key(id)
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
                None => entry.defaults.iter().any(|key| taken(key)),
                Some("") => false,
                Some(key) => taken(key),
            };
            if conflict {
                return Err(t!("palette.conflict", command = t!(other.title).to_string()));
            }
        }
        let mut changes = self.0.clone();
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
        self.0 = changes;
        Ok(())
    }
}
