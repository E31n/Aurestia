//! Song time, trim boundaries and gapless albums at the device.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::io::Cursor;
use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::{ByteOpener, Opened};
use au_audio::output::NullSink;
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, PlayItem, PlayToken};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, TrackId};
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_contracts::rt::BoxFut;
use au_testkit::audio_files::wav;
use au_testkit::{FakeEars, FakeRuntime};

struct Recording(Vec<u8>);

impl ByteOpener for Recording {
    fn open(&self, _: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        let bytes = Box::new(Cursor::new(self.0.clone()));
        Box::pin(async move { Ok(Opened { bytes, arrived: None }) })
    }
}

fn song(id: u64, duration_ms: u32) -> PlayItem {
    PlayItem {
        token: PlayToken(id),
        track: TrackId(id as i64),
        source: StreamSource::Blob { key: "pcm".into() },
        format: AudioFormat {
            codec: Codec::Wav,
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            bitrate_kbps: None,
        },
        gain: ReplayGain::default(),
        trim: Trim::default(),
        duration_ms,
        album: None,
        mix: None,
    }
}

fn play(input: &[f32], first: PlayItem, next: Option<PlayItem>, ms: u64) -> (Vec<AudioEvent>, Vec<f32>) {
    let clock = FakeRuntime::new();
    let device = NullSink::with_format(clock.clone(), 48_000, 1);
    let open = Arc::new(Recording(wav(input, 48_000, 1)));
    let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), open);
    let ears = FakeEars::new();
    audio.start(ears.clone());
    audio.set_dsp(DspSettings {
        skip_silence: true,
        volume: 1.0,
        ..Default::default()
    });
    audio.load(first, 0, true);
    if next.is_some() {
        audio.preload_next(next);
    }
    clock.advance_ms(ms);
    let events = ears.take();
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Failed { .. })));
    assert_eq!(device.underruns(), 0);
    (events, device.recorded())
}

fn check_join(events: &[AudioEvent], first_ms: u32, second_ms: u32) {
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: first_ms,
    }));
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: second_ms,
    }));
}

#[test]
fn position_and_lyrics_stay_right() {
    let mut input = vec![0.25; 500 * 48];
    input.extend(vec![0.0; 10_000 * 48]);
    input.extend(vec![-0.25; 1_000 * 48]);
    let (events, pcm) = play(&input, song(1, 11_500), None, 2_020);
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Waiting { on: true, .. })));
    let cues = [0, 500, 10_500, 10_990, 11_200];
    for (at, position, cue) in [(250, 250, 0), (1_000, 10_500, 2), (1_500, 11_000, 3)] {
        let (ms, heard) = events
            .iter()
            .find_map(|event| match event {
                AudioEvent::Position {
                    ms,
                    at_mono_ms,
                    heard_ms,
                    ..
                } if *at_mono_ms == at => Some((*ms, *heard_ms)),
                _ => None,
            })
            .expect("position at the device tick");
        assert_eq!(ms, position);
        assert_eq!(heard, at as u32);
        assert_eq!(cues.partition_point(|&start| start <= ms) - 1, cue);
    }
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(1),
        heard_ms: 2_000,
    }));
    assert!(pcm[500 * 48..1_000 * 48].iter().all(|&x| x == 0.0));
    assert!(pcm[1_000 * 48..2_000 * 48].iter().all(|&x| x < -0.24));
}

#[test]
fn trim_markers_win() {
    let mut input = vec![0.5; 2_000 * 48];
    input[107 * 48..841 * 48].fill(0.25);
    input[1_103 * 48..1_719 * 48].fill(-0.25);
    let mut first = song(1, 2_000);
    first.trim = Trim {
        start_ms: 107,
        end_ms: Some(841),
    };
    let mut second = song(2, 2_000);
    second.trim = Trim {
        start_ms: 1_103,
        end_ms: Some(1_719),
    };
    let (events, pcm) = play(&input, first, Some(second), 1_370);
    check_join(&events, 734, 616);
    assert!(pcm[..734 * 48].iter().all(|&x| (x - 0.25).abs() < 1e-4));
    assert!(pcm[734 * 48..1_350 * 48].iter().all(|&x| (x + 0.25).abs() < 1e-4));
    assert!(pcm[1_350 * 48..].iter().all(|&x| x == 0.0));
}

#[test]
fn two_short_pauses_do_not_merge_across_tracks() {
    let mut input = vec![0.0; 2_400 * 48];
    input[1_000 * 48..1_400 * 48].fill(0.25);
    let (events, pcm) = play(&input, song(1, 2_400), Some(song(2, 2_400)), 4_820);
    check_join(&events, 2_400, 2_400);
    assert!(pcm[1_400 * 48..3_400 * 48].iter().all(|&x| x == 0.0));
    assert!(pcm[3_400 * 48..3_800 * 48].iter().all(|&x| x > 0.24));
}

#[test]
fn gapless_albums_are_left_alone() {
    let mut input = vec![0.0; 4_000 * 48];
    input[1_800 * 48..2_200 * 48].fill(0.25);
    let mut first = song(1, 4_000);
    first.album = Some(AlbumId(9));
    let mut second = song(2, 4_000);
    second.album = first.album;
    let (events, pcm) = play(&input, first, Some(second), 8_020);
    check_join(&events, 4_000, 4_000);
    for (i, &x) in pcm[..8_000 * 48].iter().enumerate() {
        assert!((x - input[i % input.len()]).abs() < 1e-4, "frame {i}");
    }
}
