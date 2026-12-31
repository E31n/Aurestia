#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::engine::{
    CloseAction, HomeIntent, Intent, PlayStatus, PlaybackSlice, SettingKey, SettingsSlice, UiRequest,
};
use au_contracts::error::ErrorCode;
use au_contracts::home::Action;
use au_contracts::ids::{AlbumId, ArtistId, CoverId, TrackId};
use au_contracts::model::{AlbumRef, ArtistRef, Track};
use au_contracts::rt::BoxFut;
use au_platform::{discord, hotkeys, tray};
use au_testkit::{FakeEngine, FakeRuntime};
use serde_json::{Value, json};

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
fn discord_application_id_defaults_only_when_unset_or_blank() {
    let song = sample_song(1, None);
    let mut settings = SettingsSlice::default();
    Arc::make_mut(&mut settings.values).insert(SettingKey::DiscordPresence, json!(true));
    let id = |settings: &SettingsSlice| discord::activity(settings, &song).map(|(id, _)| id);
    let key = SettingKey::Ui("discord.application_id".into());
    let default = Some("1586247275464630294".to_owned());
    assert_eq!(id(&settings), default);
    for value in [key.default_value(), json!(""), json!(" \t ")] {
        Arc::make_mut(&mut settings.values).insert(key.clone(), value);
        assert_eq!(id(&settings), default);
    }
    for value in [
        json!("0"),
        json!("invalid"),
        json!("+42"),
        json!("18446744073709551616"),
        json!(42),
    ] {
        Arc::make_mut(&mut settings.values).insert(key.clone(), value);
        assert_eq!(id(&settings), None);
    }
    Arc::make_mut(&mut settings.values).insert(key, json!(" 42 "));
    assert_eq!(id(&settings).as_deref(), Some("42"));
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
    let (_, activity) = discord::activity(&settings, &song).expect("enabled for the test");
    assert_eq!(activity, json!({"type": 2, "details": "Seabirds", "state": "Haze"}));
    struct Session;
    static ATTEMPTS: Mutex<Vec<String>> = Mutex::new(Vec::new());
    static UPDATES: AtomicUsize = AtomicUsize::new(0);
    static CLEARS: AtomicUsize = AtomicUsize::new(0);
    impl discord::Connection for Session {
        async fn open(id: &str) -> std::io::Result<Self> {
            let mut attempts = ATTEMPTS.lock().expect("attempts");
            attempts.push(id.to_owned());
            if attempts.len() == 1 {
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
    assert!(ATTEMPTS.lock().expect("attempts").is_empty());
    engine.set_settings(settings.clone());
    rt.advance_ms(14_999);
    let default = "1586247275464630294";
    assert_eq!(ATTEMPTS.lock().expect("attempts").as_slice(), [default]);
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
    let key = SettingKey::Ui("discord.application_id".into());
    Arc::make_mut(&mut settings.values).insert(key.clone(), json!("42"));
    engine.set_settings(settings.clone());
    rt.run_until_idle();
    assert_eq!(CLEARS.load(Ordering::Relaxed), 2);
    rt.advance_ms(15_000);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 4);
    Arc::make_mut(&mut settings.values).insert(key.clone(), key.default_value());
    engine.set_settings(settings.clone());
    rt.advance_ms(15_000);
    assert_eq!(UPDATES.load(Ordering::Relaxed), 5);
    assert_eq!(
        ATTEMPTS.lock().expect("attempts").as_slice(),
        [default, default, default, "42", default]
    );
    drop(task);
    assert_eq!(CLEARS.load(Ordering::Relaxed), 4);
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

fn sample_song(id: i64, album: Option<&str>) -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Playing,
        track: Some(Track {
            id: TrackId(id),
            title: "Seabirds".into(),
            artists: vec![ArtistRef {
                id: ArtistId(2),
                name: "Haze".into(),
            }],
            album: album.map(|title| AlbumRef {
                id: AlbumId(3),
                title: title.into(),
            }),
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
    }
}

fn enabled_discord_settings() -> SettingsSlice {
    let mut settings = SettingsSlice::default();
    let values = Arc::make_mut(&mut settings.values);
    values.insert(SettingKey::DiscordPresence, json!(true));
    values.insert(SettingKey::Ui("discord.application_id".into()), json!("42"));
    settings
}

#[test]
fn listening_bar_follows_the_playback_clock_without_publishing_each_tick() {
    use au_contracts::rt::Runtime;
    static SENT: Mutex<Vec<Value>> = Mutex::new(Vec::new());
    struct Capture;
    impl discord::Connection for Capture {
        async fn open(_: &str) -> std::io::Result<Self> {
            Ok(Self)
        }
        async fn publish(&mut self, data: &Value) -> std::io::Result<()> {
            SENT.lock().expect("capture").push(data.clone());
            Ok(())
        }
        async fn disconnected(&mut self) {
            std::future::pending().await
        }
    }
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let now = rt.unix_ms() / 1_000;
    let mut song = sample_song(5, None);
    song.position_ms = 7_000;
    engine.set_settings(enabled_discord_settings());
    engine.set_playback(song.clone());
    let _task = discord::start_with::<Capture>(engine.as_ref(), rt.clone());
    rt.run_until_idle();
    let sent = || SENT.lock().expect("capture").clone();
    assert_eq!(sent()[0]["type"], 2);
    // Only the track metadata has a duration so far.
    assert_eq!(sent()[0]["timestamps"], json!({"start": now - 7, "end": now + 83}));
    for _ in 0..80 {
        rt.advance_ms(250);
        song.at_mono_ms += 250;
        song.position_ms += 250;
        engine.set_playback(song.clone());
        rt.run_until_idle();
    }
    assert_eq!(sent().len(), 1);
    song.position_ms = 60_000;
    song.seek_sequence += 1;
    engine.set_playback(song.clone());
    rt.run_until_idle();
    assert_eq!(sent()[1]["timestamps"], json!({"start": now - 40, "end": now + 50}));

    song.dsp.speed = 2.;
    song.duration_ms = 120_000;
    engine.set_playback(song.clone());
    rt.advance_ms(14_999);
    assert_eq!(sent().len(), 2);
    rt.advance_ms(1);
    assert_eq!(sent()[2]["timestamps"], json!({"start": now - 10, "end": now + 50}));

    // Repeating the same track resets its bar despite unchanged metadata.
    song.play += 1;
    song.position_ms = 0;
    song.at_mono_ms = rt.mono_ms();
    engine.set_playback(song.clone());
    rt.advance_ms(15_000);
    assert_eq!(sent()[3]["timestamps"], json!({"start": now + 35, "end": now + 95}));
    song.duration_ms = 0;
    song.track.as_mut().expect("track").duration_ms = 0;
    engine.set_playback(song);
    rt.advance_ms(15_000);
    assert_eq!(sent()[4]["type"], 2);
    assert!(sent()[4].get("timestamps").is_none());
}

#[test]
fn position_ticks_do_not_cancel_cover_lookup_or_discord_handshake() {
    use au_contracts::rt::Runtime;
    static READY: tokio::sync::Notify = tokio::sync::Notify::const_new();
    static OPENS: AtomicUsize = AtomicUsize::new(0);
    static SENT: AtomicUsize = AtomicUsize::new(0);
    struct Slow;
    impl discord::Connection for Slow {
        async fn open(_: &str) -> std::io::Result<Self> {
            OPENS.fetch_add(1, Ordering::Relaxed);
            READY.notified().await;
            Ok(Self)
        }
        async fn publish(&mut self, data: &Value) -> std::io::Result<()> {
            let index = SENT.fetch_add(1, Ordering::Relaxed);
            assert_eq!(data.get("assets").is_some(), index == 1);
            Ok(())
        }
        async fn disconnected(&mut self) {
            std::future::pending().await
        }
    }
    struct Covers(Arc<FakeRuntime>, Arc<AtomicUsize>);
    impl discord::CoverUrl for Covers {
        fn cover_url(&self, _: TrackId) -> BoxFut<'_, Option<String>> {
            self.1.fetch_add(1, Ordering::Relaxed);
            Box::pin(async {
                self.0.sleep_ms(1_100).await;
                Some("https://coverartarchive.org/release/abc/front-1200".into())
            })
        }
    }
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut song = sample_song(1, None);
    engine.set_settings(enabled_discord_settings());
    engine.set_playback(song.clone());
    let _task = discord::start_with_covers::<Slow>(engine.as_ref(), rt.clone(), Covers(rt.clone(), calls.clone()));
    rt.run_until_idle();
    for _ in 0..8 {
        rt.advance_ms(100);
        song.position_ms += 100;
        engine.set_playback(song.clone());
        rt.run_until_idle();
    }
    READY.notify_one();
    rt.run_until_idle();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(OPENS.load(Ordering::Relaxed), 1);
    assert_eq!(SENT.load(Ordering::Relaxed), 1);
    // A non-cover preference update must not discard the pending result.
    let mut changed = enabled_discord_settings();
    Arc::make_mut(&mut changed.values).insert(SettingKey::LyricsOnline, json!(false));
    engine.set_settings(changed);
    rt.run_until_idle();
    rt.advance_ms(14_999);
    assert_eq!(SENT.load(Ordering::Relaxed), 1);
    rt.advance_ms(1);
    assert_eq!(
        SENT.load(Ordering::Relaxed),
        2,
        "use the late cover at the next allowed update"
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

#[derive(Clone)]
struct FakeCovers {
    calls: Arc<AtomicUsize>,
    answer: Arc<Mutex<Option<String>>>,
}

impl discord::CoverUrl for FakeCovers {
    fn cover_url(&self, _: TrackId) -> BoxFut<'_, Option<String>> {
        let calls = self.calls.clone();
        let answer = self.answer.clone();
        Box::pin(async move {
            calls.fetch_add(1, Ordering::Relaxed);
            answer.lock().unwrap_or_else(|e| e.into_inner()).clone()
        })
    }
}

#[test]
fn discord_sends_https_cover_url_and_falls_back() {
    let mut settings = enabled_discord_settings();
    let with_album = sample_song(10, Some("Harbor"));
    let without_album = sample_song(10, None);
    let blank_album = sample_song(10, Some("   "));
    let url = "https://coverartarchive.org/release-group/abc-123/front-1200";

    let (_, payload) = discord::activity_with_cover(&settings, &with_album, Some(url)).expect("enabled");
    assert_eq!(
        payload,
        json!({
            "type": 2,
            "details": "Seabirds",
            "state": "Haze",
            "assets": {
                "large_image": url,
                "large_text": "Harbor",
            }
        })
    );

    let (_, payload) = discord::activity_with_cover(&settings, &without_album, Some(url)).expect("enabled");
    assert_eq!(payload["assets"]["large_text"], json!("Seabirds"));
    let (_, payload) = discord::activity_with_cover(&settings, &blank_album, Some(url)).expect("enabled");
    assert_eq!(payload["assets"]["large_text"], json!("Seabirds"));

    // No cover and no default asset key omits assets so Discord falls back to the app logo.
    let (_, payload) = discord::activity_with_cover(&settings, &with_album, None).expect("enabled");
    assert_eq!(payload, json!({"type": 2, "details": "Seabirds", "state": "Haze"}));

    // Configurable Art Asset key is used only when no online HTTPS cover is available.
    Arc::make_mut(&mut settings.values).insert(SettingKey::Ui("discord.default_image".into()), json!("aurestia_logo"));
    let (_, payload) = discord::activity_with_cover(&settings, &with_album, None).expect("enabled");
    assert_eq!(
        payload["assets"],
        json!({"large_image": "aurestia_logo", "large_text": "Harbor"})
    );
    let (_, payload) = discord::activity_with_cover(&settings, &with_album, Some(url)).expect("enabled");
    assert_eq!(payload["assets"]["large_image"], json!(url));

    let mut offline = settings.clone();
    Arc::make_mut(&mut offline.values).insert(SettingKey::PrivacyOfflineOnly, json!(true));
    assert!(discord::activity_with_cover(&offline, &with_album, Some(url)).is_none());

    struct RecordingSession;
    static PUBLISHED: Mutex<Vec<Value>> = Mutex::new(Vec::new());
    static CLEARS: AtomicUsize = AtomicUsize::new(0);
    impl discord::Connection for RecordingSession {
        async fn open(_: &str) -> std::io::Result<Self> {
            Ok(Self)
        }
        async fn publish(&mut self, activity: &Value) -> std::io::Result<()> {
            PUBLISHED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(activity.clone());
            Ok(())
        }
        async fn disconnected(&mut self) {
            std::future::pending().await
        }
    }
    impl Drop for RecordingSession {
        fn drop(&mut self) {
            CLEARS.fetch_add(1, Ordering::Relaxed);
        }
    }

    let calls = Arc::new(AtomicUsize::new(0));
    let answer = Arc::new(Mutex::new(Some(url.to_owned())));
    let covers = FakeCovers {
        calls: calls.clone(),
        answer: answer.clone(),
    };
    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    let mut song = with_album;
    engine.set_playback(song.clone());
    let task = discord::start_with_covers::<RecordingSession>(engine.as_ref(), rt.clone(), covers);
    rt.run_until_idle();
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    assert!(PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).is_empty());

    engine.set_settings(settings.clone());
    rt.run_until_idle();
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    {
        let sent = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["assets"], json!({"large_image": url, "large_text": "Harbor"}));
    }

    // Same track title change does not re-query cover art and still respects the 15 s interval.
    song.track.as_mut().expect("track").title = "Fog".into();
    engine.set_playback(song.clone());
    rt.advance_ms(14_999);
    assert_eq!(PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).len(), 1);
    rt.advance_ms(1);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).len(), 2);

    // Next track with no online cover falls back to discord.default_image after the 15 s slot.
    *answer.lock().unwrap_or_else(|e| e.into_inner()) = None;
    song.track.as_mut().expect("track").id = TrackId(11);
    engine.set_playback(song.clone());
    rt.advance_ms(14_999);
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    rt.advance_ms(1);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    {
        let sent = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(sent.len(), 3);
        assert_eq!(
            sent[2]["assets"],
            json!({"large_image": "aurestia_logo", "large_text": "Harbor"})
        );
    }

    // Library sync can deliver the public cover after the track has started.
    let msr = "https://web.hycdn.cn/siren/pic/20250101/0123456789abcdef0123456789abcdef.jpg";
    *answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(msr.to_owned());
    song.track.as_mut().expect("track").cover = Some(CoverId(8));
    engine.set_playback(song.clone());
    rt.advance_ms(15_000);
    assert_eq!(calls.load(Ordering::Relaxed), 3);
    assert_eq!(
        PUBLISHED.lock().unwrap_or_else(|e| e.into_inner())[3]["assets"]["large_image"],
        msr
    );

    // Offline-only clears presence and performs no cover lookups.
    engine.set_settings(offline);
    rt.run_until_idle();
    assert_eq!(CLEARS.load(Ordering::Relaxed), 1);
    *answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(url.to_owned());
    song.track.as_mut().expect("track").id = TrackId(12);
    engine.set_playback(song);
    rt.advance_ms(15_000);
    assert_eq!(calls.load(Ordering::Relaxed), 3);

    drop(task);
    assert!(rt.tasks().is_empty());
}

#[test]
fn discord_rejects_private_and_non_https_cover_urls() {
    let mut settings = enabled_discord_settings();
    let song = sample_song(20, Some("Night"));
    let too_long = format!("https://img.example/{}", "a".repeat(250));
    let bad_urls = [
        "",
        "https://",
        "http://coverartarchive.org/release-group/abc/front-1200",
        "file:///C:/music/cover.jpg",
        "javascript:alert(1)",
        "https://user:pass@img.example/cover.jpg",
        "https://localhost/cover.jpg",
        "https://localhost:4533/rest/getCoverArt",
        "https://sub.localhost/cover.jpg",
        "https://nas.local/cover.jpg",
        "https://music.internal/cover.jpg",
        "https://jellyfin.lan/cover.jpg",
        "https://media.home.arpa/cover.jpg",
        "https://jellyfin/Items/1/Images/Primary",
        "https://127.0.0.1/cover.jpg",
        "https://10.0.0.5/cover.jpg",
        "https://172.16.0.5/cover.jpg",
        "https://192.168.1.10:8096/Items/1/Images/Primary",
        "https://100.64.0.1/cover.jpg",
        "https://169.254.1.1/cover.jpg",
        "https://0x7f.0.0.1/cover.jpg",
        "https://[::1]/cover.jpg",
        "https://[fc00::1]/cover.jpg",
        "https://img.example/cover.jpg ",
        "https://img.example/cover\n.jpg",
        "https://img.example\\@evil.example/cover.jpg",
        "https://img.example:0/cover.jpg",
        "https://img.example:abc/cover.jpg",
        too_long.as_str(),
    ];

    for bad in bad_urls {
        assert!(discord::valid_cover_url(bad).is_none(), "expected rejection: {bad:?}");
        let (_, payload) = discord::activity_with_cover(&settings, &song, Some(bad)).expect("enabled");
        assert!(payload.get("assets").is_none(), "assets must be omitted for {bad:?}");
    }

    for bad_key in [
        "",
        "http://192.168.1.1/a.png",
        "file:///logo.png",
        "../logo",
        "a/b",
        "key with space",
    ] {
        assert!(
            discord::valid_asset_key(bad_key).is_none(),
            "expected rejection: {bad_key:?}"
        );
        Arc::make_mut(&mut settings.values).insert(SettingKey::Ui("discord.default_image".into()), json!(bad_key));
        let (_, payload) = discord::activity_with_cover(&settings, &song, None).expect("enabled");
        assert!(
            payload.get("assets").is_none(),
            "assets must be omitted for {bad_key:?}"
        );
    }

    struct CaptureSession;
    static CAPTURED: Mutex<Vec<Value>> = Mutex::new(Vec::new());
    impl discord::Connection for CaptureSession {
        async fn open(_: &str) -> std::io::Result<Self> {
            Ok(Self)
        }
        async fn publish(&mut self, activity: &Value) -> std::io::Result<()> {
            CAPTURED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(activity.clone());
            Ok(())
        }
        async fn disconnected(&mut self) {
            std::future::pending().await
        }
    }

    let engine = FakeEngine::new();
    let rt = FakeRuntime::new();
    engine.set_playback(song);
    engine.set_settings(enabled_discord_settings());
    let covers = FakeCovers {
        calls: Arc::new(AtomicUsize::new(0)),
        answer: Arc::new(Mutex::new(Some(
            "https://192.168.1.10:8096/Items/1/Images/Primary".into(),
        ))),
    };
    let task = discord::start_with_covers::<CaptureSession>(engine.as_ref(), rt.clone(), covers);
    rt.run_until_idle();
    let sent = CAPTURED.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(sent.len(), 1);
    assert!(sent[0].get("assets").is_none());
    drop(sent);
    drop(task);
    assert!(rt.tasks().is_empty());
}
