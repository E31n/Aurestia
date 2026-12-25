//! Song time and transitions as heard at the device, including its output queue.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::io::Cursor;
use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::{ByteOpener, Files, Opened};
use au_audio::output::NullSink;
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, PlayItem, PlayToken};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_contracts::rt::BoxFut;
use au_testkit::audio_files::{fixture, sine, wav};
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

struct LongTone;

impl ByteOpener for LongTone {
    fn open(&self, _: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        Box::pin(async {
            let bytes = Box::new(Cursor::new(wav(&sine(440.0, 47.0, 48_000), 48_000, 1)));
            Ok(Opened { bytes, arrived: None })
        })
    }
}

struct Rig {
    clock: Arc<FakeRuntime>,
    device: NullSink,
    audio: Arc<dyn AudioBackend>,
    ears: Arc<FakeEars>,
}

impl Rig {
    fn new(speed: f32, crossfade_ms: u32, open: Arc<dyn ByteOpener>) -> Self {
        let clock = FakeRuntime::new();
        let device = NullSink::with_format(clock.clone(), 48_000, 1);
        let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), open);
        let ears = FakeEars::new();
        audio.start(ears.clone());
        audio.set_dsp(DspSettings {
            speed,
            crossfade_ms,
            volume: 1.0,
            ..Default::default()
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

#[test]
fn position_follows_the_song() {
    let rig = Rig::new(0.75, 0, Arc::new(LongTone));
    let mut item = song(1);
    item.format.codec = Codec::Wav;
    item.duration_ms = 47_000;
    item.source = StreamSource::Blob { key: "tone".into() };
    rig.audio.load(item, 0, true);
    let mut last = 0;
    for event in rig.after(60_000) {
        if let AudioEvent::Position {
            token: PlayToken(1),
            ms,
            at_mono_ms,
            heard_ms,
            ..
        } = event
        {
            // Lyric cues use the absolute song position at every tick, even before the final one.
            let expected = (at_mono_ms * 3 / 4) as u32;
            assert!(
                ms.abs_diff(expected) <= 20,
                "at {at_mono_ms} ms: {ms}, expected {expected}"
            );
            assert!(heard_ms.abs_diff(expected) <= 20);
            last = ms;
        }
    }
    assert!(last.abs_diff(45_000) <= 20, "last position {last}");
    assert_eq!(rig.device.underruns(), 0);
}

#[test]
fn gapless_still_holds() {
    let rig = Rig::new(1.25, 0, Arc::new(Files));
    rig.audio.load(song(1), 0, true);
    rig.audio.preload_next(Some(song(2)));
    let early = rig.after(1_199);
    assert!(!early.iter().any(|e| matches!(e, AudioEvent::Advanced { .. })));
    let events = rig.after(11);
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_500,
    }));
    assert!(rig.after(1_200).contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500,
    }));
    let pcm = rig.device.recorded();
    let join = &pcm[56_600..58_600];
    assert!(join.windows(2).all(|w| (w[0] - w[1]).abs() < 0.06));
    assert!(join.chunks(100).all(|w| w.iter().any(|x| x.abs() > 0.2)));
    assert_eq!(rig.device.underruns(), 0);
}

#[test]
fn crossfade_counts_song_time_on_both_sides() {
    let rig = Rig::new(1.25, 500, Arc::new(Files));
    rig.audio.load(song(1), 0, true);
    rig.audio.preload_next(Some(song(2)));
    assert!(!rig.after(990).iter().any(|e| matches!(e, AudioEvent::Advanced { .. })));
    let events = rig.after(20);
    assert!(events.iter().any(|event| matches!(event,
        AudioEvent::Advanced { from: PlayToken(1), to: PlayToken(2), heard_ms }
        if heard_ms.abs_diff(1_250) <= 1
    )));
    assert!(rig.after(1_000).contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500,
    }));
    let pcm = rig.device.recorded();
    assert!(pcm[55_000..60_000].windows(2).all(|w| (w[0] - w[1]).abs() < 0.06));
    assert_eq!(rig.device.underruns(), 0);
}
