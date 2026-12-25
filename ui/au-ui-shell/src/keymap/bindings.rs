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
}

pub(super) fn chord(stroke: &Keystroke, cx: &App) -> String {
    let mut stroke = stroke.clone();
    if stroke.key == " " || stroke.key_char.as_deref() == Some(" ") {
        stroke.key = "space".into();
    }
    stroke.unparse(cx.platform_info().os).to_lowercase()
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
            .chain(saved.map(String::as_str).filter(|key| !key.is_empty()))
    }

    pub fn label(&self, id: &str, reg: &Registry) -> String {
        shortcuts(reg)
            .find(|entry| entry.id == id)
            .map(|entry| self.keys(entry).map(display).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    }

    pub fn changed(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }

    pub fn edit(&mut self, id: &str, stroke: Option<&Keystroke>, ui: &UiCx, cx: &App) -> Result<(), SharedString> {
        let reg = Registry::get(cx);
        let Some(entry) = shortcuts(reg).find(|entry| entry.id == id) else {
            return Err(t!("palette.unavailable"));
        };
        let key = stroke.map(|stroke| chord(stroke, cx));
        let reset = key.is_none() || key.as_deref() == Some("delete");
        let replacement = key.as_deref().filter(|key| *key != "backspace");
        if matches!(
            replacement,
            Some("alt-left" | "alt-right" | "tab" | "shift-tab" | "enter")
        ) {
            return Err(t!("palette.reserved"));
        }
        for other in shortcuts(reg).filter(|other| other.id != id) {
            let taken = |key: &str| self.keys(other).any(|bound| bound == key);
            let conflict = if reset {
                entry.defaults.iter().any(|key| taken(key))
            } else {
                replacement.is_some_and(taken)
            };
            if conflict {
                return Err(t!("palette.conflict", command = t!(other.title).to_string()));
            }
        }
        let mut changes = self.0.clone();
        if reset {
            changes.remove(id);
        } else {
            changes.insert(id.to_owned(), replacement.unwrap_or_default().to_owned());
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
