//! The device keeps running while song time stands still.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::Files;
use au_audio::output::{NullSink, OutputDevice, Sink};
use au_contracts::audio::{AmbientLayer, AudioBackend, AudioEvent, PlayItem, PlayToken};
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_testkit::audio_files::fixture;
use au_testkit::{FakeEars, FakeRuntime};

fn rain() -> Vec<AmbientLayer> {
    vec![AmbientLayer {
        sound: "rain".into(),
        volume: 1.0,
    }]
}

#[test]
fn works_without_music() {
    let clock = FakeRuntime::new();
    let device = NullSink::with_format(clock.clone(), 48_000, 1);
    let audio: Arc<dyn AudioBackend> = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(Files));
    let ears = FakeEars::new();
    audio.start(ears.clone());
    let token = PlayToken(1);
    audio.load(
        PlayItem {
            token,
            track: TrackId(1),
            source: StreamSource::File {
                path: fixture("sine-1.flac").to_string_lossy().into_owned(),
            },
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: None,
                bit_depth: None,
                channels: None,
                bitrate_kbps: None,
            },
            gain: ReplayGain::default(),
            trim: Trim::default(),
            duration_ms: 1_500,
            album: None,
            mix: None,
        },
        0,
        false,
    );
    audio.set_ambient(rain());
    clock.advance_ms(2_000);
    let events = ears.take();
    assert!(events.iter().any(|e| matches!(e, AudioEvent::Loaded { .. })));
    assert!(!events.iter().any(|e| matches!(
        e,
        AudioEvent::Started { .. } | AudioEvent::Position { ms: 1.., .. } | AudioEvent::Ended { .. }
    )));
    let output = device.recorded();
    assert!(output.len() >= 96_000);
    for block in output[48_000..96_000].as_chunks::<4800>().0 {
        assert!(block.iter().any(|x| x.abs() > 0.01));
        assert!(block.iter().all(|x| x.abs() < 0.25));
    }
    audio.set_ambient(Vec::new());
    clock.advance_ms(1_000);
    let quiet = device.recorded();
    assert!(quiet[quiet.len() - 4800..].iter().all(|x| *x == 0.0));
    // Resume from a stopped sink so the first block begins exactly at play(), not at
    // the next 10 ms device request. The paused track still has its full duration.
    clock.advance_ms(7_100);
    assert_eq!(device.device(), None);
    audio.play();
    clock.advance_ms(1_499);
    assert!(!ears.take().iter().any(|e| matches!(e, AudioEvent::Ended { .. })));
    clock.advance_ms(1);
    assert!(ears.take().contains(&AudioEvent::Ended { token, heard_ms: 1_500 }));
}

#[test]
fn ambient_alone_opens_and_drains_the_device() {
    let clock = FakeRuntime::new();
    let device = NullSink::with_format(clock.clone(), 48_000, 1);
    let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(Files));
    audio.start(FakeEars::new());
    audio.set_ambient(rain());
    clock.advance_ms(1_000);
    assert!(device.device().is_some());
    let before = device.recorded().len();
    assert!(before >= 48_000);
    audio.set_ambient(Vec::new());
    clock.advance_ms(400);
    // 200 ms of queued frames followed by the 300 ms fade.
    assert!(device.device().is_some());
    assert!(device.recorded()[before + 16_800..].iter().any(|x| x.abs() > 0.005));
    clock.advance_ms(600);
    assert_eq!(device.device(), None);
    assert_eq!(device.underruns(), 0);
}

#[test]
fn lost_device_does_not_redirect_ambient() {
    let clock = FakeRuntime::new();
    let device = NullSink::with_format(clock.clone(), 48_000, 1);
    let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(Files));
    let ears = FakeEars::new();
    audio.start(ears.clone());
    let old = device.devices().remove(0);
    let spare = OutputDevice {
        key: "dev:spare".into(),
        ..old.clone()
    };
    audio.set_output(Some(old.key.clone()));
    audio.set_ambient(rain());
    clock.advance_ms(500);
    assert_eq!(device.device(), Some(old.key.clone()));
    device.set_devices(vec![spare.clone()]);
    clock.advance_ms(500);
    assert!(ears.take().contains(&AudioEvent::OutputLost { device: old.key }));
    audio.set_ambient(rain());
    clock.advance_ms(500);
    assert_eq!(device.device(), None);
    audio.set_ambient(Vec::new());
    audio.set_ambient(rain());
    clock.advance_ms(500);
    assert_eq!(device.device(), Some(spare.key));
    assert!(device.recorded().iter().any(|x| x.abs() > 0.01));
}
