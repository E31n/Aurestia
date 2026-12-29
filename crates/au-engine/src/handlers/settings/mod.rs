//! Settings.

use std::sync::Arc;

use au_contracts::engine::{SettingKey, SettingsIntent};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;
use au_store::settings::SettingsRepo;
use serde_json::Value;

use crate::handlers::library;
use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    if cx.db().is_err() {
        return None;
    }
    let hold = cx.hold();
    let own = cx.clone();
    Some(cx.spawn(async move {
        if let Ok(db) = own.db() {
            match SettingsRepo::new(db.clone()).all().await {
                Ok(values) => own.slices.settings.update(|settings| {
                    settings.values = Arc::new(values);
                    if let Ok(net) = own.net() {
                        net.set_offline_only(settings.privacy_offline_only());
                    }
                }),
                Err(error) => tracing::warn!(%error, "the settings could not be read"),
            }
        }
        drop(hold);
    }))
}

/// `Set` and `Reset`.
pub(crate) async fn handle(cx: &EngineCx, intent: SettingsIntent) -> Result<(), CoreError> {
    match intent {
        SettingsIntent::RestorePreferences { data } => crate::handlers::sources::backup::restore(cx, data).await,
        SettingsIntent::Set { key, value } => set(cx, key, value).await,
        SettingsIntent::Reset { key } => {
            let value = key.default_value();
            set(cx, key, value).await
        }
        SettingsIntent::Login { .. } | SettingsIntent::Logout { .. } => unfilled(),
        _ => unfilled(),
    }
}

async fn set(cx: &EngineCx, key: SettingKey, value: Value) -> Result<(), CoreError> {
    let repo = SettingsRepo::new(cx.db()?.clone());
    repo.set(key.clone(), value).await?;
    let stored = repo.get(key.clone()).await?;
    let shows_other_songs = key == SettingKey::LibraryKeepWhenOff;
    cx.slices.settings.update(|settings| {
        let mut values = (*settings.values).clone();
        values.insert(key.clone(), stored);
        settings.values = Arc::new(values);
        if key == SettingKey::PrivacyOfflineOnly
            && let Ok(net) = cx.net()
        {
            net.set_offline_only(settings.privacy_offline_only());
        }
    });
    if shows_other_songs {
        library::shown_again(cx).await;
    }
    Ok(())
}
