//! Manual transitions as heard at the device.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::{ByteOpener, Files, Opened};
use au_audio::output::NullSink;
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, GainMode, PlayItem, PlayToken};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, Runtime};
use au_testkit::audio_files::{fixture, sine};
use au_testkit::{FakeEars, FakeRuntime};

fn song(id: u64) -> PlayItem {
    let name = if id == 2 { "sine-2.flac" } else { "sine-1.flac" };
    PlayItem {
        token: PlayToken(id),
        track: TrackId(id as i64),
        source: StreamSource::File {
            path: fixture(name).to_string_lossy().into_owned(),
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
    }
}

struct Rig {
    clock: Arc<FakeRuntime>,
    device: NullSink,
    audio: Arc<dyn AudioBackend>,
    ears: Arc<FakeEars>,
}

impl Rig {
    fn new(settings: DspSettings, delay: u64) -> Self {
        let clock = FakeRuntime::new();
        let device = NullSink::with_format(clock.clone(), 48_000, 1);
        let opener = LateSecond(clock.clone(), delay);
        let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(opener));
        let ears = FakeEars::new();
        audio.start(ears.clone());
        audio.set_dsp(DspSettings {
            volume: 1.0,
            gain_mode: GainMode::Track,
            ..settings
        });
        Self {
            clock,
            device,
            audio,
            ears,
        }
    }

    fn after(&self, ms: u64) -> Vec<AudioEvent> {
        self.clock.advance_ms(ms);
        self.ears.take()
    }
}

struct LateSecond(Arc<dyn Runtime>, u64);

impl ByteOpener for LateSecond {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        if self.1 == 0 || !matches!(&source, StreamSource::File { path } if path.ends_with("sine-2.flac")) {
            return Files.open(source);
        }
        let wait = self.0.sleep_ms(self.1);
        Box::pin(async move {
            wait.await;
            Files.open(source).await
        })
    }
}

#[test]
fn immediate_pause_is_silent_from_the_next_block() {
    let rig = Rig::new(
        DspSettings {
            fade_on_pause: false,
            ..Default::default()
        },
        0,
    );
    rig.audio.load(song(1), 0, true);
    rig.after(250);
    let before = rig.device.recorded();
    assert!(before.iter().any(|s| s.abs() > 0.1));
    rig.audio.pause();
    assert!(rig.after(100).contains(&AudioEvent::Paused { token: PlayToken(1) }));
    let out = rig.device.recorded();
    assert!(out.len() > before.len() + 240);
    // The device blends every cut over 5 ms.
    assert!(out[before.len() + 240..].iter().all(|&s| s == 0.0));
}

fn skipping(ms: u32, delay: u64) -> Rig {
    Rig::new(
        DspSettings {
            crossfade_on_skip: true,
            crossfade_ms: ms,
            ..Default::default()
        },
        delay,
    )
}

fn skip(rig: &Rig) -> usize {
    rig.audio.load(song(1), 0, true);
    rig.after(250);
    let at = rig.device.recorded().len();
    rig.audio.load(song(2), 0, true);
    at
}

#[test]
fn off_is_bit_identical_to_plain_load() {
    let plain = Rig::new(DspSettings::default(), 0);
    let off = Rig::new(
        DspSettings {
            crossfade_ms: 500,
            ..Default::default()
        },
        0,
    );
    let zero = skipping(0, 0);
    for rig in [&plain, &off, &zero] {
        skip(rig);
        rig.after(750);
    }
    assert_eq!(plain.device.recorded(), off.device.recorded());
    assert_eq!(plain.device.recorded(), zero.device.recorded());
}

#[test]
fn equal_power_overlap_keeps_the_new_clock() {
    let rig = skipping(500, 0);
    let at = skip(&rig);
    let events = rig.after(1_550);
    assert!(events.contains(&AudioEvent::Started { token: PlayToken(2) }));
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Advanced { .. })));
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500,
    }));
    let out = rig.device.recorded();
    // The old song goes on with the very next frame. Its fall is counted from what was heard, one block earlier.
    let source = sine(440.0, 1.5, 48_000);
    for (i, &sample) in out[at..at + 60_000].iter().enumerate().skip(240) {
        let rise = angle(i).sin();
        let old = source.get(at + i).copied().unwrap_or_default() * angle(i + 480).cos();
        assert!(sample.abs() <= 1.0);
        assert!((sample - source[i] * rise - old).abs() < 1e-3, "frame {i}");
    }
}

/// Of a fade over 500 ms.
fn angle(frame: usize) -> f32 {
    std::f32::consts::FRAC_PI_2 * frame.min(23_999) as f32 / 23_999.0
}

#[test]
fn late_song_rises_from_silence_after_the_old_song_runs_out() {
    for (ms, tail) in [(300, 300), (4_000, 1_250)] {
        let rig = skipping(ms, 1_500);
        let at = skip(&rig);
        let waiting = rig.after(1_450);
        assert!(!waiting.iter().any(|event| matches!(
            event,
            AudioEvent::Advanced { .. } | AudioEvent::Started { .. } | AudioEvent::Ended { .. }
        )));
        let out = rig.device.recorded();
        let end = at + tail * 48;
        assert!(out[end - 2_400..end].iter().any(|s| s.abs() > 0.005));
        assert!(out[end..].iter().all(|&s| s == 0.0));
        let events = rig.after(250);
        assert!(events.contains(&AudioEvent::Started { token: PlayToken(2) }));
        let out = rig.device.recorded();
        let start = at + 1_500 * 48;
        assert!(out[start..start + 480].iter().all(|s| s.abs() < 0.06));
        assert!(out[start + 4_800..].iter().any(|s| s.abs() > 0.04));
    }
}

#[test]
fn pause_or_seek_while_opening_ends_the_farewell() {
    for pause in [true, false] {
        let rig = skipping(500, 1_000);
        skip(&rig);
        rig.after(100);
        let at = rig.device.recorded().len();
        if pause {
            rig.audio.pause();
        } else {
            rig.audio.seek(PlayToken(2), 300, 1);
        }
        rig.after(100);
        let out = rig.device.recorded();
        assert!(out[at..at + 240].iter().any(|s| s.abs() > 0.01));
        assert!(out[at + 240..].iter().all(|&s| s == 0.0));
    }
}

#[test]
fn a_second_skip_replaces_the_first_farewell() {
    let rig = skipping(500, 0);
    let begun = skip(&rig);
    rig.after(100);
    let at = rig.device.recorded().len();
    rig.audio.load(song(3), 0, true);
    let events = rig.after(1_550);
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Advanced { .. })));
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(3),
        heard_ms: 1_500,
    }));
    let out = rig.device.recorded();
    let source = sine(440.0, 1.5, 48_000);
    // Neither song jumps: the second goes on from its half risen level, the first keeps falling below it.
    let first = |i: usize| source.get(at + i).copied().unwrap_or_default() * angle(at - begun + i + 480).cos();
    let risen = angle(at - begun - 480).sin();
    for (i, &sample) in out[at..at + 60_000].iter().enumerate().skip(240) {
        let old = (source[at - begun + i] * risen + first(i)) * angle(i + 480).cos();
        assert!((sample - source[i] * angle(i).sin() - old).abs() < 2e-3, "frame {i}");
    }
}

#[test]
fn a_song_that_never_began_leaves_the_fade_alone() {
    let rig = skipping(500, 5_000);
    let at = skip(&rig);
    rig.after(100);
    rig.audio.load(song(2), 0, true);
    rig.after(500);
    let out = rig.device.recorded();
    let source = sine(440.0, 1.5, 48_000);
    for (i, &sample) in out[at..at + 28_000].iter().enumerate().skip(240) {
        let old = source[at + i] * angle(i + 480).cos();
        assert!((sample - old).abs() < 2e-3, "frame {i}");
    }
}
