//! Settings through the public engine and a real store.
#![cfg(test)]

use au_contracts::engine::{EngineApi, Intent, SettingKey, SettingsIntent};
use au_engine::EngineBuilder;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::settings::SettingsRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime};
use serde_json::json;

#[test]
fn a_choice_made_during_startup_outlives_the_first_load() {
    let rt = FakeRuntime::new();
    let db = rt
        .block_on(Db::open(
            DbConfig {
                location: DbLocation::Memory,
                readers: 1,
            },
            rt.clone(),
        ))
        .unwrap();
    let repo = SettingsRepo::new(db.clone());
    for (key, value) in [
        (SettingKey::PrivacyOfflineOnly, json!(false)),
        (SettingKey::PlaybackAutoplay, json!(false)),
    ] {
        rt.block_on(repo.set(key, value)).unwrap();
    }
    let engine = EngineBuilder {
        rt: rt.clone(),
        db: Some(db),
        files: FakeFiles::new(),
        platform: FakePlatform::new(),
        audio: FakeAudio::new(rt.clone()),
        net: None,
        factories: Default::default(),
        hooks: Default::default(),
    }
    .build();
    // Nothing has run yet, so this competes with the first read of the store.
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PrivacyOfflineOnly,
        value: json!(true),
    }));
    rt.run_until_idle();

    let shown = engine.slices().settings.borrow().clone();
    assert!(shown.privacy_offline_only(), "the new choice stays");
    assert!(!shown.autoplay(), "the stored settings are loaded as well");
    let stored = rt.block_on(repo.get(SettingKey::PrivacyOfflineOnly)).unwrap();
    assert_eq!(stored, json!(true));
}
