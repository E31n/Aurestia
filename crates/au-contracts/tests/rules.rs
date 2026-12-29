//! Numbers and promises that the contract gives.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::audio::{DspSettings, EqCurve, GainMode};
use au_contracts::engine::{ConnectIntent, Intent, LoginService, LoginState, Quality, SettingKey};
use au_contracts::engine::{SettingsIntent, SettingsSlice, ShuffleRules, TranslateService};
use au_contracts::home::Accent;
use au_contracts::model::{AudioFormat, Codec, MusicalKey};
use au_contracts::platform::{Private, Secret, crossing};
use au_contracts::provider::{Header, StreamSource};
use au_contracts::theme::Rgba;
use serde_json::json;

#[test]
fn waveform_bytes_round_trip() {
    use au_contracts::engine::QueryResult;

    let levels: Vec<u8> = (0..=255).cycle().take(400).collect();
    let answer = QueryResult::Waveform(levels.clone());
    let wire = json!({"kind": "waveform", "value": levels});
    assert_eq!(serde_json::to_value(&answer).unwrap(), wire);
    assert_eq!(serde_json::from_value::<QueryResult>(wire).unwrap(), answer);
}

#[test]
fn dsp_defaults_match_table() {
    let expected = DspSettings {
        volume: 0.8,
        muted: false,
        gain_mode: GainMode::Auto,
        preamp_db: 0.0,
        untagged_db: 0.0,
        eq: None,
        crossfade_ms: 0,
        speed: 1.0,
        pitch_semitones: 0.0,
        balance: 0.0,
        mono: false,
        skip_silence: false,
        crossfade_on_skip: false,
        fade_on_pause: true,
    };
    assert_eq!(DspSettings::default(), expected);
    let centres: Vec<f32> = EqCurve::flat().bands.iter().map(|band| band.freq_hz).collect();
    assert_eq!(
        centres,
        [31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0]
    );
    assert!(
        EqCurve::flat()
            .bands
            .iter()
            .all(|band| band.gain_db == 0.0 && band.q == 1.41 && band.on)
    );
    let saved_by_an_older_app: DspSettings = serde_json::from_value(json!({ "volume": 0.5 })).unwrap();
    assert_eq!(
        saved_by_an_older_app,
        DspSettings {
            volume: 0.5,
            ..expected
        }
    );
}

#[test]
fn format_rank_order() {
    let lossless = |bits, rate| AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(rate),
        bit_depth: Some(bits),
        channels: Some(2),
        bitrate_kbps: None,
    };
    let lossy = |codec, kbps| AudioFormat {
        codec,
        sample_rate_hz: Some(48_000),
        bit_depth: None,
        channels: Some(2),
        bitrate_kbps: Some(kbps),
    };
    let best_first = [
        lossless(24, 96_000),
        lossless(16, 44_100),
        lossy(Codec::Opus, 192),
        lossy(Codec::Mp3, 256),
        lossy(Codec::Mp3, 128),
    ];
    assert!(
        best_first.windows(2).all(|pair| pair[0].rank() > pair[1].rank()),
        "{:?}",
        best_first.map(|f| f.rank())
    );
    assert!(lossless(16, 44_100).rank() > lossy(Codec::Mp3, u32::MAX).rank());
    assert!(
        lossless(u8::MAX, u32::MAX).rank() > lossless(24, 96_000).rank(),
        "nonsense in a file is no crash"
    );
}

#[test]
fn camelot_codes() {
    let code = |pitch_class, minor| MusicalKey { pitch_class, minor }.camelot();
    assert_eq!(
        [code(0, false), code(9, true), code(6, false), code(3, true)],
        ["8B", "8A", "2B", "2A"]
    );
    let mut all: Vec<String> = (0..24).map(|n| code(n % 12, n >= 12)).collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), 24, "every key has a code of its own");
    assert_eq!(code(u8::MAX, true), "2A", "nonsense in a file is no crash");
}

#[test]
fn every_setting_has_default_and_validator() {
    for key in SettingKey::ALL {
        let name = key.to_string();
        assert_eq!(name.parse(), Ok(key.clone()));
        assert_eq!(serde_json::to_value(key).unwrap(), json!(name));
        assert_eq!(key.check(&key.default_value()), Ok(()), "{name}");
        assert!(
            key.check(&json!({ "no": ["such", "thing"] })).is_err() || key.default_value().is_object(),
            "{name}"
        );
    }
    let wrong = [
        ("theme.contrast", json!(101)),
        ("playback.dsp", json!({ "speed": 3.0 })),
        ("playback.dsp", json!({ "eq": { "preampDb": 0.0, "bands": [] } })),
        ("shuffle.rules", json!({ "recencyWeight": -0.1 })),
        ("connect.relay", json!("ftp://example.com")),
        ("lyrics.translate_to", json!("")),
        (
            "lyrics.translate_service",
            json!({ "kind": "libreTranslate", "url": "not an address" }),
        ),
        ("app.language", json!("not a tag")),
        ("theme.accent", json!("blue")),
    ];
    for (name, value) in wrong {
        let key: SettingKey = name.parse().unwrap();
        assert!(key.check(&value).is_err(), "{name} takes {value}");
    }
    assert!("no.such.setting".parse::<SettingKey>().is_err() && "ui.".parse::<SettingKey>().is_err());

    let ui = SettingKey::Ui("columns".into());
    assert_eq!(ui.to_string(), "ui.columns");
    assert_eq!(ui.check(&json!({ "any": ["thing", 1, null] })), Ok(()));
    assert_eq!(
        ui.check(&json!("x".repeat((16 << 10) - 2))),
        Ok(()),
        "with its quotes exactly 16 KiB"
    );
    assert!(ui.check(&json!("x".repeat((16 << 10) - 1))).is_err());
}

#[test]
fn settings_are_read_as_their_types() {
    let empty = SettingsSlice::default();
    assert_eq!(
        (empty.quality_metered(), empty.autoplay(), empty.theme_accent()),
        (Quality::Kbps192, true, Accent::Auto)
    );
    assert_eq!(
        empty.shuffle_rules(),
        ShuffleRules {
            artist_gap: 3,
            album_gap: 1,
            recency_weight: 0.5,
            skip_under_s: 0,
            skip_rating_at_most: 0
        }
    );
    assert_eq!(empty.ui::<u32>("columns"), None);

    let values = [
        ("playback.autoplay", json!(true)),
        ("theme.accent", json!("#E9B44C")),
        ("theme.contrast", json!(250)),
        (
            "lyrics.translate_service",
            json!({ "kind": "libreTranslate", "url": "http://nas:5000" }),
        ),
        ("theme.reduce_motion", json!(true)),
        ("ui.columns", json!(3)),
    ];
    let values = values
        .map(|(name, value)| (name.parse().unwrap(), value))
        .into_iter()
        .collect();
    let slice = SettingsSlice {
        values: Arc::new(values),
        logins: vec![],
    };
    assert!(slice.autoplay());
    assert_eq!(
        slice.theme_accent(),
        Accent::Fixed {
            color: Rgba(0xE9B4_4CFF)
        }
    );
    assert_eq!(
        slice.theme_contrast(),
        0,
        "a value that is not allowed reads as the default"
    );
    assert_eq!(
        slice.lyrics_translate_service(),
        TranslateService::LibreTranslate {
            url: "http://nas:5000".into()
        }
    );
    assert_eq!(slice.theme_reduce_motion(), Some(true));
    assert_eq!(slice.ui("columns"), Some(3));
}

#[test]
fn secret_never_leaks() {
    assert_eq!(format!("{:?}", Secret::new("hunter2")), "Secret(***)");
    let login = || {
        let secret = Some(Secret::new("hunter2"));
        Intent::Settings(SettingsIntent::Login {
            service: LoginService::ListenBrainz,
            secret,
        })
    };
    assert!(!format!("{:?}", login()).contains("hunter2"));
    assert!(serde_json::to_string(&login()).is_err());

    let text = crossing(|| {
        #[cfg(not(target_family = "wasm"))]
        {
            let elsewhere = std::thread::spawn(move || serde_json::to_string(&login()).is_err());
            assert!(elsewhere.join().unwrap(), "only this thread is crossing");
        }
        serde_json::to_string(&login())
    });
    let there: Intent = serde_json::from_str(&text.unwrap()).unwrap();
    assert_eq!(there, login(), "the engine gets the secret itself");
    assert!(serde_json::to_string(&login()).is_err(), "crossing is over");

    let panicked = std::panic::catch_unwind(|| crossing(|| panic!("in the middle")));
    assert!(
        panicked.is_err() && serde_json::to_string(&login()).is_err(),
        "also after a panic"
    );
    crossing(|| crossing(|| ()));
    assert!(serde_json::to_string(&login()).is_err());
}

#[test]
fn keys_in_addresses_stay_out_of_logs() {
    let address = || Private::new("https://music.example/stream?t=k3y");
    let stream = StreamSource::Http {
        url: address(),
        headers: vec![Header {
            name: "Authorization".into(),
            value: Private::new("Bearer k3y"),
        }],
        supports_range: true,
        content_length: None,
        expires_at: None,
        format: AudioFormat {
            codec: Codec::Opus,
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            bitrate_kbps: None,
        },
    };
    let logged = [
        format!("{stream:?}"),
        format!("{:?}", LoginState::Waiting { url: address() }),
        format!("{:?}", Intent::Connect(ConnectIntent::Pair { link: address() })),
    ];
    assert!(!logged.concat().contains("k3y"), "{logged:?}");
    let sent = serde_json::to_string(&stream).unwrap();
    assert_eq!(sent.matches("k3y").count(), 2, "but it does travel");
}

#[cfg(target_family = "wasm")]
#[test]
fn a_browser_future_can_keep_a_local_handle() {
    let handle = std::rc::Rc::new(42_u32);
    let _: au_contracts::rt::BoxFut<'static, u32> = Box::pin(async move { *handle });
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn traits_move_between_threads() {
    use au_contracts::audio::AudioBackend;
    use au_contracts::engine::EngineApi;
    use au_contracts::provider::{MediaProvider, ScanSink};
    use std::sync::mpsc::channel;
    use std::thread;

    fn may_move<T: Send + 'static>() {}
    may_move::<Arc<dyn AudioBackend>>();
    may_move::<Arc<dyn EngineApi>>();

    // A scan is started here and goes on there.
    fn scan(provider: Arc<dyn MediaProvider>, mut sink: Box<dyn ScanSink>) -> thread::JoinHandle<()> {
        let (send, receive) = channel();
        let future: au_contracts::rt::BoxFut<'static, bool> =
            Box::pin(async move { provider.scan(None, &mut *sink).await.is_ok() });
        send.send(future).unwrap();
        thread::spawn(move || drop(receive.recv()))
    }
    let _: fn(_, _) -> _ = scan;
}
