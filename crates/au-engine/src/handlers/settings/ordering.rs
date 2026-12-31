//! Keep a settings write open while the other domains run to their next wait.

use std::sync::Arc;

use au_contracts::audio::{OutputDevice, OutputKind};
use au_contracts::engine::{DownloadIntent, EngineApi, Intent, Quality, SettingKey, SoundIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::BoxFut;
use au_net::http::{BodyStream, Net, NetConfig, Transport, TransportRequest};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::settings::SettingsRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime};
use serde_json::json;

use super::Writes;
use crate::EngineBuilder;
use crate::spine::Part;

// Downloads require a Net, but background artwork must never leave the fake runtime.
struct Offline;

impl Transport for Offline {
    fn execute(&self, _: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async { Err(CoreError::new(ErrorCode::NotFound, "no fixture")) })
    }
}

#[test]
fn cache_and_device_writes_wait_for_settings() -> Result<(), Box<dyn std::error::Error>> {
    let rt = FakeRuntime::new();
    let db = rt.block_on(Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        rt.clone(),
    ))?;
    let repo = SettingsRepo::new(db.clone());
    rt.block_on(repo.set(SettingKey::CacheLimitBytes, json!(4096)))?;
    let audio = FakeAudio::new(rt.clone());
    audio.set_outputs(vec![OutputDevice {
        key: "desk".into(),
        name: "Desk".into(),
        kind: OutputKind::Speakers,
        is_default: true,
        sample_rate_hz: None,
    }]);
    let engine = EngineBuilder {
        rt: rt.clone(),
        db: Some(db),
        files: FakeFiles::new(),
        platform: FakePlatform::new(),
        audio,
        net: Some(Net::new(
            NetConfig {
                transport: Some(Arc::new(Offline)),
                ..Default::default()
            },
            rt.clone(),
        )),
        factories: Default::default(),
        hooks: Default::default(),
    }
    .build();
    let cx = engine.cx(Part::Settings);
    let writes = cx.state::<Writes>();
    assert!(writes.0.try_lock().is_err(), "startup reserved the first write");
    rt.block_on(engine.ready());
    rt.run_until_idle();

    let writing = writes.0.try_lock()?;
    engine.dispatch(Intent::Download(DownloadIntent::SetCacheLimit { bytes: 8192 }));
    engine.dispatch(Intent::Sound(SoundIntent::SaveDevice { device: "desk".into() }));
    rt.run_until_idle();
    assert_eq!(rt.block_on(repo.get(SettingKey::CacheLimitBytes))?, json!(4096));
    assert_eq!(cx.slices.settings.get().cache_limit_bytes(), 4096);
    assert!(rt.block_on(repo.device_profiles())?.is_empty());
    drop(writing);
    rt.run_until_idle();
    assert_eq!(rt.block_on(repo.get(SettingKey::CacheLimitBytes))?, json!(8192));
    assert_eq!(cx.slices.settings.get().cache_limit_bytes(), 8192);
    assert_eq!(rt.block_on(repo.device_profiles())?.len(), 1);

    // Pause a Set after publishing the new value. Only after it finishes may
    // sound move that choice to the device and restore the network defaults.
    let writing = writes.0.try_lock()?;
    let key = SettingKey::PlaybackQualityWifi;
    rt.block_on(repo.set(key.clone(), json!(Quality::Kbps128)))?;
    cx.slices.settings.update(|settings| {
        Arc::make_mut(&mut settings.values).insert(key.clone(), json!(Quality::Kbps128));
    });
    rt.run_until_idle();
    assert_eq!(rt.block_on(repo.get(key.clone()))?, json!(Quality::Kbps128));
    drop(writing);
    rt.run_until_idle();
    assert_eq!(rt.block_on(repo.get(key))?, json!(Quality::Original));
    assert_eq!(rt.block_on(repo.device_profiles())?[0].quality, Some(Quality::Kbps128));
    assert_eq!(cx.slices.settings.get().quality_metered(), Quality::Kbps128);

    let writing = writes.0.try_lock()?;
    engine.dispatch(Intent::Sound(SoundIntent::ForgetDevice { device: "desk".into() }));
    rt.run_until_idle();
    assert_eq!(rt.block_on(repo.device_profiles())?.len(), 1);
    drop(writing);
    rt.run_until_idle();
    assert!(rt.block_on(repo.device_profiles())?.is_empty());
    assert_eq!(cx.slices.settings.get().quality_wifi(), Quality::Original);
    rt.block_on(engine.shutdown());
    Ok(())
}
