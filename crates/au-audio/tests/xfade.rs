//! Check the transition at the device, including time spent in the output ring.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::{ByteOpener, Files, Opened};
use au_audio::output::NullSink;
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, GainMode, PlayItem, PlayToken};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, TrackId};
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
    fn new(fade: u32, delay: u64) -> Self {
        let clock = FakeRuntime::new();
        let device = NullSink::with_format(clock.clone(), 48_000, 1);
        let opener = LateSecond(clock.clone(), delay);
        let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(opener));
        let ears = FakeEars::new();
        audio.start(ears.clone());
        audio.set_dsp(DspSettings {
            volume: 1.0,
            gain_mode: GainMode::Track,
            crossfade_ms: fade,
            ..Default::default()
        });
        Self {
            clock,
            device,
            audio,
            ears,
        }
    }

    fn play(&self, first: PlayItem, second: PlayItem) {
        self.audio.load(first, 0, true);
        self.audio.preload_next(Some(second));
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

fn advanced(heard_ms: u32) -> AudioEvent {
    AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms,
    }
}

fn no_advance(events: &[AudioEvent]) {
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Advanced { .. })));
}

fn check_pcm(output: &[f32], expected: &[f32]) {
    assert_eq!(output.len(), expected.len());
    for (i, (a, b)) in output.iter().zip(expected).enumerate() {
        assert!((a - b).abs() < 1e-3, "frame {i}: got {a}, expected {b}");
    }
}

#[test]
fn same_album_in_order_stays_gapless() {
    let mut first = song(1);
    let mut second = song(2);
    first.album = Some(AlbumId(42));
    second.album = first.album;
    let rig = Rig::new(500, 0);
    rig.play(first, second);
    assert!(rig.after(3_000).contains(&advanced(1_500)));
    let baseline = Rig::new(0, 0);
    baseline.play(song(1), song(2));
    assert!(baseline.after(3_000).contains(&advanced(1_500)));
    let out = rig.device.recorded();
    assert_eq!(&out[..144_000], &baseline.device.recorded()[..144_000]);
    check_pcm(&out[..144_000], &sine(440.0, 3.0, 48_000));
}

#[test]
fn short_songs() {
    for (a, b) in [(900, 1_500), (1_500, 900)] {
        let mut first = song(1);
        first.trim.end_ms = Some(a);
        let mut second = song(2);
        second.trim.start_ms = 1_500 - b;
        let rig = Rig::new(12_000, 0);
        rig.play(first, second);
        let events = rig.after(2_100);
        assert!(events.contains(&advanced(a - 150)));
        assert!(events.contains(&AudioEvent::Ended {
            token: PlayToken(2),
            heard_ms: b,
        }));
    }
}

#[test]
fn advanced_comes_at_the_middle() {
    let rig = Rig::new(500, 0);
    let mut second = song(2);
    second.gain.track_db = Some(-6.0);
    rig.play(song(1), second);
    no_advance(&rig.after(1_249));
    assert!(rig.after(1).contains(&advanced(1_250)));
    let events = rig.after(1_250);
    no_advance(&events);
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500,
    }));
    let mut expected = sine(440.0, 2.5, 48_000);
    let gain = 10.0_f32.powf(-6.0 / 20.0);
    for (i, sample) in expected[48_000..72_000].iter_mut().enumerate() {
        let (incoming, outgoing) = (std::f32::consts::FRAC_PI_2 * i as f32 / 23_999.0).sin_cos();
        *sample *= outgoing + gain * incoming;
    }
    for sample in &mut expected[72_000..] {
        *sample *= gain;
    }
    check_pcm(&rig.device.recorded()[..120_000], &expected);
}

#[test]
fn skip_during_a_fade() {
    let rig = Rig::new(500, 0);
    rig.play(song(1), song(2));
    no_advance(&rig.after(1_100));
    let at = rig.device.recorded().len();
    rig.audio.load(song(3), 0, true);
    let events = rig.after(1_530);
    no_advance(&events);
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(3),
        heard_ms: 1_500,
    }));
    check_pcm(
        &rig.device.recorded()[at + 240..at + 72_000],
        &sine(440.0, 1.5, 48_000)[240..],
    );
}

#[test]
fn seek_during_a_fade() {
    let rig = Rig::new(500, 0);
    rig.play(song(1), song(2));
    no_advance(&rig.after(1_100));
    let at = rig.device.recorded().len();
    rig.audio.seek(PlayToken(1), 200, 1);
    no_advance(&rig.after(1_040));
    check_pcm(
        &rig.device.recorded()[at + 240..at + 38_400],
        &sine(440.0, 1.5, 48_000)[9_600 + 240..48_000],
    );
    // A replacement starts on the next device block. The audible song time is exact.
    assert!(rig.after(30).contains(&advanced(2_150)));
}

#[test]
fn pause_during_a_fade() {
    let rig = Rig::new(500, 0);
    rig.play(song(1), song(2));
    no_advance(&rig.after(1_100));
    let at = rig.device.recorded().len();
    rig.audio.pause();
    let paused = rig.after(500);
    assert!(paused.contains(&AudioEvent::Paused { token: PlayToken(1) }));
    no_advance(&paused);
    assert!(rig.device.recorded()[at + 30 * 48..].iter().all(|&s| s == 0.0));
    rig.audio.play();
    // The existing pause ramp plays another 30 ms before stopping.
    no_advance(&rig.after(110));
    assert!(rig.after(30).contains(&advanced(1_250)));
    assert!(rig.after(1_250).contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500,
    }));
}

#[test]
fn next_preload_preserves_the_tail_and_tap() {
    let rig = Rig::new(500, 0);
    rig.play(song(1), song(2));
    assert!(rig.after(1_250).contains(&advanced(1_250)));
    rig.audio.preload_next(Some(song(3)));
    let tap = rig.audio.tap().expect("native tap");
    no_advance(&rig.after(100));
    let mut recent = [0.0; 1_024];
    let info = tap.latest(&mut recent);
    assert!(info.playing);
    assert_eq!(info.written as usize, recent.len());
    let recorded = rig.device.recorded();
    let now = 1_350 * 48;
    assert!((0..48 * 50).any(|lag| recent == recorded[now - lag - recent.len()..now - lag]));
    let events = rig.after(2_200);
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(2),
        to: PlayToken(3),
        heard_ms: 1_250,
    }));
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(3),
        heard_ms: 1_500,
    }));
    // The outgoing tail extends past the 200 ms ring already produced at Advanced.
    let out = rig.device.recorded();
    let expected = sine(440.0, 1.5, 48_000);
    for i in 70_000..72_000 {
        let (b, a) = (std::f32::consts::FRAC_PI_2 * (i - 48_000) as f32 / 23_999.0).sin_cos();
        assert!((out[i] - expected[i] * (a + b)).abs() < 1e-3, "tail frame {i}");
    }
}

#[test]
fn slow_network() {
    let rig = Rig::new(500, 1_100);
    rig.play(song(1), song(2));
    let events = rig.after(3_000);
    let heard = events.iter().find_map(|e| match e {
        AudioEvent::Advanced { heard_ms, .. } => Some(*heard_ms),
        _ => None,
    });
    assert!((1_251..1_500).contains(&heard.expect("a shorter fade")));
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Waiting { on: true, .. })));
    assert_eq!(rig.device.underruns(), 0);
    let out = rig.device.recorded();
    assert!(
        out[..2_500 * 48]
            .chunks(480)
            .all(|block| block.iter().any(|x| x.abs() > 0.1))
    );
}
