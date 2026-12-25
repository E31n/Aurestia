//! The device keeps running while song time stands still.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::Files;
use au_audio::output::NullSink;
use au_contracts::audio::{AmbientLayer, AudioBackend, AudioEvent, PlayItem, PlayToken};
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_testkit::audio_files::fixture;
use au_testkit::{FakeEars, FakeRuntime};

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
    audio.set_ambient(vec![AmbientLayer {
        sound: "rain".into(),
        volume: 1.0,
    }]);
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
    audio.play();
    clock.advance_ms(1_499);
    assert!(!ears.take().iter().any(|e| matches!(e, AudioEvent::Ended { .. })));
    clock.advance_ms(1);
    assert!(ears.take().contains(&AudioEvent::Ended { token, heard_ms: 1_500 }));
}
