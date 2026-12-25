//! Page tests. The live source runs the same Wasm in a dedicated worker.
#![cfg(test)]
#![cfg(target_family = "wasm")]

use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::rc::Rc;
use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::{ByteOpener, Opened};
use au_audio::decode::ByteSource;
use au_audio::output::{NullSink, Place, Sink};
use au_audio::output_web::{AudioWorker, WebBackend, WebOutput, WebSink};
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, PcmTap, PlayItem, PlayToken};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_contracts::rt::BoxFut;
use au_testkit::audio_files::sine;
use au_testkit::{FakeEars, FakeRuntime};
use js_sys::Float32Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{AudioWorkletNode, MessageChannel, MessagePort};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(module = "/src/output_web/browser_tests.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn offline(script: &str, samples: Float32Array) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn live(
        module: JsValue,
        node: &AudioWorkletNode,
        feed: MessagePort,
        rate: u32,
        mode: &str,
        seconds: u32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    async fn effect(node: &AudioWorkletNode, feed: MessagePort) -> Result<(), JsValue>;
    async fn turn();
}

struct Bytes(Cursor<&'static [u8]>);

impl Read for Bytes {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Seek for Bytes {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.0.seek(from)
    }
}

impl ByteSource for Bytes {
    fn len(&self) -> Option<u64> {
        Some(self.0.get_ref().len() as u64)
    }

    fn is_live(&self) -> bool {
        false
    }
}

struct Fixtures;

impl ByteOpener for Fixtures {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        let data: &'static [u8] = match source {
            StreamSource::Blob { key } if key == "2" => include_bytes!("../../au-testkit/fixtures/audio/sine-2.flac"),
            _ => include_bytes!("../../au-testkit/fixtures/audio/sine-1.flac"),
        };
        Box::pin(async move {
            Ok(Opened {
                bytes: Box::new(Bytes(Cursor::new(data))),
                arrived: None,
            })
        })
    }
}

fn song(id: u64) -> PlayItem {
    PlayItem {
        token: PlayToken(id),
        track: TrackId(id as i64),
        source: StreamSource::Blob { key: id.to_string() },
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

#[wasm_bindgen_test]
async fn gapless_in_browser() {
    // Offline rendering can outrun the producer. Prepare both songs through AUD-03 before starting the graph.
    let clock = FakeRuntime::new();
    let device = NullSink::with_format(clock.clone(), 48_000, 2);
    let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(Fixtures));
    let ears = FakeEars::new();
    audio.start(ears.clone());
    audio.set_dsp(DspSettings {
        volume: 1.0,
        ..Default::default()
    });
    audio.load(song(1), 0, true);
    audio.preload_next(Some(song(2)));
    clock.advance_ms(3_000);
    assert!(ears.take().contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_500,
    }));
    let input = Float32Array::from(&device.recorded()[..288_000]);
    let output = offline(include_str!("../src/output_web/worklet.js"), input)
        .await
        .expect("render");
    let stereo = Float32Array::new(&output).to_vec();
    assert_eq!(stereo.len(), 288_000);
    for (index, sample) in sine(440.0, 3.0, 48_000).into_iter().enumerate() {
        for channel in 0..2 {
            assert!(
                (stereo[channel * 144_000 + index] - sample).abs() < 1e-3,
                "frame {index}"
            );
        }
    }
}

// Exported only by this test binary. A new value replaces all queued samples at the next render.
#[wasm_bindgen]
pub struct Source {
    _sink: WebSink,
    next: Rc<Cell<Option<f32>>>,
}

#[wasm_bindgen]
impl Source {
    #[wasm_bindgen(constructor)]
    pub fn new(port: MessagePort, rate: u32) -> Self {
        let mut sink = WebSink::new(port, rate);
        let next = Rc::new(Cell::new(None));
        let control = next.clone();
        let mut level = 0.5;
        sink.start(Box::new(move |ask| {
            let change = control.take();
            if let Some(value) = change {
                level = value;
            }
            ask.samples.fill(level);
            if change.is_some() { Place::Now } else { Place::Next }
        }))
        .expect("sink");
        Self { _sink: sink, next }
    }

    pub fn replace(&self, value: f32) {
        self.next.set(Some(value));
    }
}

async fn exercise(mode: &str, seconds: u32) {
    let output = WebOutput::open().await.expect("worklet");
    output.resume().await.expect("resume");
    live(
        wasm_bindgen::module(),
        output.node(),
        output.feed_port(),
        output.sample_rate_hz(),
        mode,
        seconds,
    )
    .await
    .expect("live audio");
}

#[wasm_bindgen_test]
async fn busy_page_does_not_stutter() {
    exercise("busy", 2).await;
}

#[wasm_bindgen_test]
async fn volume_and_pause_are_immediate() {
    exercise("controls", 1).await;
}

#[wasm_bindgen_test]
async fn background_tab_keeps_playing() {
    // Use AU_WEB_AUDIO_SECONDS=300 for the five-minute run, 600 for qualification.
    let seconds = option_env!("AU_WEB_AUDIO_SECONDS")
        .map(|value| value.parse::<u32>().expect("duration in seconds"))
        .unwrap_or(4);
    assert!(seconds >= 4);
    exercise("background", seconds).await;
}

#[wasm_bindgen_test]
async fn worklet_plays_effect_before_first_song() {
    let output = WebOutput::open().await.expect("worklet");
    output.resume().await.expect("resume");
    effect(output.node(), output.feed_port()).await.expect("effect");
    assert_eq!(output.latest(&mut [0.0; 64]).written, 0);
}

#[wasm_bindgen_test]
async fn waits_for_a_click() {
    // Keep the gate shut even on browsers that permit autoplay. Use real MessagePorts on both sides.
    let output = WebOutput::waiting().await.expect("suspended output");
    let link = MessageChannel::new().expect("commands");
    let clock = FakeRuntime::new();
    let _worker = AudioWorker::new(
        clock.clone(),
        Arc::new(Fixtures),
        link.port1(),
        output.page_port(),
        output.feed_port(),
        output.sample_rate_hz(),
    );
    let backend = WebBackend::new(link.port2());
    let ears = FakeEars::new();
    backend.start(ears.clone());
    let id = u64::MAX - 1;
    backend.load(song(id), 0, false);
    backend.play();
    let mut events = Vec::new();
    for _ in 0..20 {
        turn().await;
        clock.run_until_idle();
        events.extend(ears.take());
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::Loaded { token, .. } if token.0 == id))
    );
    let started = AudioEvent::Started { token: PlayToken(id) };
    assert!(!events.contains(&started));
    assert!(output.waiting_for_gesture());
    output.resume().await.expect("first gesture");
    for _ in 0..20 {
        turn().await;
        clock.advance_ms(5);
        events.extend(ears.take());
    }
    assert!(!output.waiting_for_gesture());
    assert_eq!(events.iter().filter(|e| **e == started).count(), 1);
    assert!(backend.outputs().iter().any(|device| device.is_default));
    let mut mono = [0.0; 128];
    assert!(output.latest(&mut mono).playing);
    assert!(mono.iter().any(|sample| sample.abs() > 0.1));

    backend.pause();
    backend.seek(PlayToken(id), 850, 1);
    for _ in 0..20 {
        turn().await;
        clock.advance_ms(5);
    }
    let replies = ears.take();
    let pause = replies
        .iter()
        .position(|e| matches!(e, AudioEvent::Paused { .. }))
        .expect("pause");
    let seek = replies
        .iter()
        .position(|e| matches!(e, AudioEvent::Position { seq: 1, ms: 850, .. }))
        .expect("seek");
    assert!(pause < seek);
    assert!(!output.latest(&mut mono).playing);
}
