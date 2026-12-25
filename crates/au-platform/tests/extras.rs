#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_contracts::engine::{
    CloseAction, HomeIntent, Intent, PlayStatus, PlaybackSlice, SettingKey, SettingsSlice, UiRequest,
};
use au_contracts::error::ErrorCode;
use au_contracts::home::Action;
use au_contracts::ids::{ArtistId, CoverId, TrackId};
use au_contracts::model::{ArtistRef, Track};
use au_platform::{discord, hotkeys, tray};
use au_testkit::{FakeEngine, FakeRuntime};
use serde_json::json;

#[test]
fn closing_to_tray_is_a_choice() {
    let mut settings = SettingsSlice::default();
    assert_eq!(tray::on_close(&settings, true), CloseAction::Ask);
    for choice in [CloseAction::Tray, CloseAction::Quit] {
        Arc::make_mut(&mut settings.values).insert(SettingKey::DesktopCloseAction, json!(choice));
        assert_eq!(tray::on_close(&settings, true), choice);
        assert_eq!(tray::on_close(&settings, false), CloseAction::Quit);
    }
}

#[test]
fn shortcut_conflict_is_reported() {
    let mut registered = Vec::new();
    let mut shortcuts = hotkeys::Shortcuts::default();
    let errors = shortcuts.bind(
        [
            ("Ctrl+Shift+A".to_owned(), Action::new("app.open")),
            ("shift+control+a".to_owned(), Action::new("home.preset")),
            ("Ctrl+Alt+B".to_owned(), Action::new("app.open")),
        ],
        |key| {
            registered.push(key.id());
            registered.len() == 1
        },
    );
    assert_eq!(registered.len(), 2, "only the first spelling reaches the OS");
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|error| error.code == ErrorCode::Conflict));
    assert!(errors[1].message.contains("Ctrl+Alt+B"));
    assert_eq!(shortcuts.action(registered[0]), Some(&Action::new("app.open")));
    assert!(shortcuts.action(registered[1]).is_none());
}

#[test]
fn discord_off_by_default() {
    let mut settings = SettingsSlice::default();
    let mut song = PlaybackSlice {
        status: PlayStatus::Playing,
        track: Some(Track {
            id: TrackId(1),
            title: "Seabirds".into(),
            artists: vec![ArtistRef {
                id: ArtistId(2),
                name: "Haze".into(),
            }],
            album: None,
            disc_no: None,
            track_no: None,
            year: None,
            genres: vec!["Hidden".into()],
            duration_ms: 90_000,
            cover: Some(CoverId(7)),
            versions: vec![],
            state: Default::default(),
            trim: Default::default(),
            bpm: None,
            key: None,
        }),
        ..Default::default()
    };
    assert!(!settings.discord_presence());
    assert!(discord::activity(&settings, &song).is_none());
    Arc::make_mut(&mut settings.values).insert(SettingKey::DiscordPresence, json!(true));
    let key = SettingKey::Ui("discord.application_id".into());
    for invalid in ["", "0", "invalid"] {
        Arc::make_mut(&mut settings.values).insert(key.clone(), json!(invalid));
        assert!(discord::activity(&settings, &song).is_none());
    }
    Arc::make_mut(&mut settings.values).insert(key, json!("1"));
    let (_, activity) = discord::activity(&settings, &song).expect("enabled for the test");
    assert_eq!(activity, json!({"details": "Seabirds", "state": "Haze"}));
    struct Session;
    static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
    static UPDATES: AtomicUsize = AtomicUsize::new(0);
    static CLEARS: AtomicUsize = AtomicUsize::new(0);
    impl discord::Connection for Session {
        async fn open(_: &str) -> std::io::Result<Self> {
            if ATTEMPTS.fetch_add(1, Ordering::Relaxed) == 0 {
                return Err(std::io::ErrorKind::NotConnected.into());
            }
            Ok(Self)
        }
        async fn publish(&mut self, _: &serde_json::Value) -> std::io::Result<()> {
            UPDATES.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        async fn disconnected(&mut self) {
            std::future::pending().await
        }
    }
    impl Drop for Session {
        fn drop(&mut self) {
            CLEARS.fetch_add(1, Ordering::Relaxed);
        }
    }
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    engine.set_playback(song.clone());
    let task = discord::start_with::<Session>(engine.as_ref(), rt.clone());
    rt.run_until_idle();
    assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 0);
    engine.set_settings(settings.clone());
    rt.advance_ms(14_999);
    assert_eq!(ATTEMPTS.load(Ordering::Relaxed), 1);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 0);
    rt.advance_ms(1);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 1);
    song.track.as_mut().expect("track").title = "Fog".into();
    engine.set_playback(song.clone());
    rt.advance_ms(14_999);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 1);
    rt.advance_ms(1);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 2);
    song.status = PlayStatus::Paused;
    engine.set_playback(song.clone());
    rt.run_until_idle();
    assert_eq!(CLEARS.load(Ordering::Relaxed), 1);
    assert!(discord::activity(&settings, &song).is_none());
    song.status = PlayStatus::Playing;
    engine.set_playback(song.clone());
    rt.advance_ms(15_000);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 3);
    drop(task);
    assert_eq!(CLEARS.load(Ordering::Relaxed), 2);
    assert!(rt.tasks().is_empty());
    Arc::make_mut(&mut settings.values).insert(SettingKey::PrivacyOfflineOnly, json!(true));
    assert!(discord::activity(&settings, &song).is_none());
}

#[test]
fn closed_to_tray_still_listens() {
    let engine = FakeEngine::new();
    let raises = Arc::new(AtomicUsize::new(0));
    let count = raises.clone();
    let screen = tray::listening(engine.clone(), move || {
        count.fetch_add(1, Ordering::Relaxed);
    });
    let rt = FakeRuntime::new();
    for _ in 0..2 {
        let pending = screen.next_request();
        tray::dispatch(engine.as_ref(), Action::new("app.open"));
        assert!(
            matches!(engine.intents().last(), Some(Intent::Home(HomeIntent::Act { action })) if action.name == "app.open")
        );
        engine.request(UiRequest::Raise);
        assert!(matches!(rt.block_on(pending), UiRequest::Raise));
    }
    engine.request(UiRequest::Command {
        id: "next".into(),
        grants: None,
    });
    assert!(matches!(rt.block_on(screen.next_request()), UiRequest::Command { .. }));
    assert_eq!(raises.load(Ordering::Relaxed), 2, "transport does not steal focus");
}
