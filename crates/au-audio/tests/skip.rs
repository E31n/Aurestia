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
use au_testkit::audio_files::fixture;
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
    assert!(out[before.len()..].iter().all(|&s| s == 0.0));
}
