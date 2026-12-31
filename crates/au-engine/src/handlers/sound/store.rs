//! The session saves the DSP that was heard last. Keep the fallback separate so a restart
//! on speakers cannot inherit the headphones' volume.

use std::sync::Arc;

use au_contracts::audio::{DspSettings, EqCurve};
use au_contracts::engine::{EqOrigin, EqProfile, Intent, NoticeLevel, SettingKey, SettingsSlice, SoundIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::EqProfileId;
use au_dsp::eq::builtin_presets;
use au_store::settings::SettingsRepo;
use serde::{Deserialize, Serialize};

use super::profiles::{Book, Profiles, limits};
use crate::handlers::settings::Writes;
use crate::spine::{EngineCx, notice};

#[derive(Serialize, Deserialize)]
struct Saved {
    dsp: DspSettings,
    eq: Option<EqProfileId>,
}

fn default_key() -> SettingKey {
    SettingKey::Ui("engine.sound.default".into())
}

fn offered_key() -> SettingKey {
    SettingKey::Ui("engine.sound.offered".into())
}

fn custom_key(device: &str) -> SettingKey {
    use std::fmt::Write as _;
    let mut key = String::from("engine.sound.eq.");
    for byte in device.bytes() {
        let _ = write!(key, "{byte:02x}");
    }
    SettingKey::Ui(key)
}

fn fallback<T: Default>(cx: &EngineCx, result: Result<T, CoreError>) -> T {
    result.unwrap_or_else(|error| {
        cx.report(&error);
        T::default()
    })
}

pub(super) async fn read(cx: &EngineCx) -> Book {
    let mut book = Book::default();
    let repo = cx.db().ok().cloned().map(SettingsRepo::new);
    let mut settings = SettingsSlice::default();
    if let Some(repo) = &repo {
        settings.values = {
            let writes = cx.state::<Writes>();
            let _writing = writes.0.lock().await;
            Arc::new(fallback(cx, repo.all().await))
        };
        // A device is asked about once, not once a day.
        if let Some(value) = settings.values.get(&offered_key()) {
            book.offered = serde_json::from_value(value.clone()).unwrap_or_default();
        }
        book.sound.eq_profiles = fallback(cx, repo.eq_profiles().await);
        book.sound.eq_profiles.retain(|p| validate(&p.curve).is_ok());
        book.sound.devices = fallback(cx, repo.device_profiles().await);
        if let Some(value) = settings.values.get(&default_key())
            && let Ok(saved) = serde_json::from_value::<Saved>(value.clone())
            && SettingKey::PlaybackDsp.check(&serde_json::json!(saved.dsp)).is_ok()
        {
            book.default = saved.dsp;
            book.default_eq = saved.eq;
        } else {
            if let Some(value) = settings.values.get(&SettingKey::PlaybackDsp) {
                book.default = serde_json::from_value(value.clone()).unwrap_or_default();
            }
            book.pending.default = !book.sound.devices.is_empty();
        }
        for device in &mut book.sound.devices {
            if device.device.starts_with("cast:")
                || device
                    .eq
                    .is_some_and(|id| !book.sound.eq_profiles.iter().any(|p| p.id == id))
            {
                device.eq = None;
            } else if device.eq.is_none()
                && let Some(value) = settings.values.get(&custom_key(&device.device))
                && let Ok(curve) = serde_json::from_value(value.clone())
                && validate(&curve).is_ok()
            {
                book.custom.insert(device.device.clone(), curve);
            }
        }
    }
    // Device rows have a foreign key, so built-ins need real, stable row IDs too.
    for (index, (name, curve)) in builtin_presets().into_iter().enumerate() {
        if let Some(preset) = book
            .sound
            .eq_profiles
            .iter_mut()
            .find(|p| p.origin == EqOrigin::Builtin && p.name == name)
        {
            preset.curve = curve;
            continue;
        }
        let mut id = EqProfileId(-1 - index as i64);
        if let Some(repo) = &repo {
            match repo
                .save_eq_profile(None, name.into(), EqOrigin::Builtin, curve.clone())
                .await
            {
                Ok(saved) => id = saved,
                Err(error) => cx.report(&error),
            }
        }
        book.sound.eq_profiles.push(EqProfile {
            id,
            name: name.into(),
            origin: EqOrigin::Builtin,
            curve,
        });
    }
    if let Some(id) = book.default_eq {
        book.default.eq = book.preset(id).map(|p| p.curve.clone());
        if book.default.eq.is_none() {
            book.default_eq = None;
        }
    } else {
        book.default_eq = book.matching(book.default.eq.as_ref());
    }
    book.quality = limits(&settings);
    book.shown = book.quality;
    book.slices = Some(cx.slices.clone());
    book
}

pub(super) fn validate(curve: &EqCurve) -> Result<(), CoreError> {
    let dsp = DspSettings {
        eq: Some(curve.clone()),
        ..DspSettings::default()
    };
    SettingKey::PlaybackDsp
        .check(&serde_json::json!(dsp))
        .map_err(|message| CoreError::new(ErrorCode::InvalidInput, message))
}

/// The writer lock serialises these snapshots with explicit saves, deletes and forgets.
/// Edits during a write mark their device dirty again.
pub(super) async fn flush(cx: &EngineCx, profiles: &Profiles) {
    let (pending, devices, default, quality, offered) = {
        let mut book = profiles.book();
        let pending = std::mem::take(&mut book.pending);
        let devices = book
            .sound
            .devices
            .iter()
            .filter(|p| pending.devices.contains(&p.device))
            .map(|p| (p.clone(), book.custom.get(&p.device).cloned()))
            .collect::<Vec<_>>();
        let default = Saved {
            dsp: book.default.clone(),
            eq: book.default_eq,
        };
        (pending, devices, default, book.quality, book.offered.clone())
    };
    for device in pending.offers {
        let mut offer = notice(NoticeLevel::Info, "sound.offer");
        offer.args.insert("name".into(), device.name);
        offer.action = Some(Intent::Sound(SoundIntent::SaveDevice { device: device.key }));
        cx.notice(offer);
    }
    let Ok(db) = cx.db() else { return };
    let repo = SettingsRepo::new(db.clone());
    if pending.offered {
        fallback(cx, repo.set(offered_key(), serde_json::json!(offered)).await);
    }
    if pending.default {
        fallback(cx, repo.set(default_key(), serde_json::json!(default)).await);
    }
    if pending.quality {
        fallback(
            cx,
            repo.set(SettingKey::PlaybackQualityWifi, serde_json::json!(quality[0]))
                .await,
        );
        fallback(
            cx,
            repo.set(SettingKey::PlaybackQualityMetered, serde_json::json!(quality[1]))
                .await,
        );
    }
    for (device, custom) in devices {
        let changed = pending
            .curves
            .contains(&device.device)
            .then(|| custom_key(&device.device));
        fallback(cx, repo.save_device_profile(device, cx.rt.unix_ms()).await);
        if let Some(key) = changed {
            fallback(cx, repo.set(key, serde_json::json!(custom)).await);
        }
    }
}

pub(super) async fn forget(cx: &EngineCx, device: String) -> Result<(), CoreError> {
    let repo = SettingsRepo::new(cx.db()?.clone());
    repo.delete_device_profile(device.clone()).await?;
    fallback(cx, repo.set(custom_key(&device), serde_json::Value::Null).await);
    Ok(())
}
