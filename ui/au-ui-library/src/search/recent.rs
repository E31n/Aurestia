//! What was searched for lately, kept in the setting `ui.search`.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use gpui_kit::Context;
use serde::{Deserialize, Serialize};

use super::SearchView;

const SETTING: &str = "search";
const MOST: usize = 10;
/// In characters. A setting has little room, and a longer text is no search anybody repeats.
const LONGEST: usize = 200;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// Newest first.
    recent: Vec<String>,
}

/// Newest first. What cannot be read counts as nothing.
pub(super) fn read(settings: &SettingsSlice) -> Vec<String> {
    let kept: Kept = settings.ui(SETTING).unwrap_or_default();
    let mut recent = Vec::new();
    for text in kept.recent.iter().rev() {
        put_first(&mut recent, text);
    }
    recent
}

fn put_first(recent: &mut Vec<String>, text: &str) {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > LONGEST {
        return;
    }
    let folded = text.to_lowercase();
    recent.retain(|other| other.to_lowercase() != folded);
    recent.insert(0, text.to_owned());
    recent.truncate(MOST);
}

impl SearchView {
    /// The text in the field was worth something: a result of it was used, or the user pressed Enter.
    pub(super) fn remember(&mut self, cx: &mut Context<Self>) {
        let mut recent = self.recent.clone();
        put_first(&mut recent, &self.text);
        self.keep(recent, cx);
    }

    pub(super) fn forget_recent(&mut self, cx: &mut Context<Self>) {
        self.keep(Vec::new(), cx);
    }

    fn keep(&mut self, recent: Vec<String>, cx: &mut Context<Self>) {
        if self.recent == recent {
            return;
        }
        self.recent.clone_from(&recent);
        cx.notify();
        match serde_json::to_value(Kept { recent }) {
            Ok(value) => self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui(SETTING.to_owned()),
                value,
            })),
            Err(error) => tracing::warn!(%error, "the recent searches cannot be saved"),
        }
    }
}
