//! Colours that follow the cover.

mod cache;
mod listen;
mod palette;

use std::sync::Arc;

use au_contracts::engine::{SettingKey, ThemeIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::TaskHandle;
use au_store::settings::SettingsRepo;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;

use crate::spine::{EngineCx, unfilled};

/// Whether the system is dark. Until the window has told, we believe so.
struct System(watch::Sender<bool>);

impl Default for System {
    fn default() -> Self {
        Self(watch::Sender::new(true))
    }
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let playback = cx.slices.playback.watch();
    let queue = cx.slices.queue.watch();
    let settings = cx.slices.settings.watch();
    let system = cx.state::<System>().0.subscribe();
    let hold = cx.hold();
    Some(cx.spawn(listen::run(cx.clone(), playback, queue, settings, system, hold)))
}

pub(crate) async fn handle(cx: &EngineCx, intent: ThemeIntent) -> Result<(), CoreError> {
    let (key, value) = match intent {
        ThemeIntent::SetMode { mode } => (SettingKey::ThemeMode, encode(mode)?),
        ThemeIntent::SetAccent { accent } => (SettingKey::ThemeAccent, encode(accent)?),
        ThemeIntent::SetContrast { percent } => (SettingKey::ThemeContrast, encode(percent)?),
        ThemeIntent::SetReduceMotion { on } => (SettingKey::ThemeReduceMotion, encode(on)?),
        ThemeIntent::SystemLooks { dark } => {
            cx.state::<System>().0.send_replace(dark);
            return Ok(());
        }
        _ => return unfilled(),
    };
    let repo = SettingsRepo::new(cx.db()?.clone());
    repo.set(key.clone(), value).await?;
    let stored = repo.get(key.clone()).await?;
    cx.slices.settings.update(|settings| {
        let mut values = (*settings.values).clone();
        values.insert(key.clone(), stored);
        settings.values = Arc::new(values);
    });
    Ok(())
}

fn encode<T: Serialize>(value: T) -> Result<Value, CoreError> {
    serde_json::to_value(value).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))
}
