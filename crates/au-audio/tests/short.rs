//! Generated sounds through the real backend and its buffered device.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::HashMap;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_audio::backend::RustAudio;
use au_audio::bytes::{ByteOpener, Opened};
use au_audio::decode::ByteSource;
use au_audio::output::{NullSink, Sink};
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, PlayItem, PlayToken};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_contracts::rt::BoxFut;
use au_testkit::audio_files::{sine, wav};
use au_testkit::{FakeEars, FakeRuntime};

struct Bytes(Cursor<Arc<[u8]>>);

impl Read for Bytes {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.read(out)
    }
}

impl Seek for Bytes {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.0.seek(to)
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

#[derive(Default)]
struct Library {
    files: HashMap<String, Arc<[u8]>>,
    opens: AtomicUsize,
}

impl ByteOpener for Library {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        let file = match source {
            StreamSource::File { path } => self.files.get(&path).cloned(),
            _ => None,
        };
        Box::pin(async move {
            let file = file.ok_or_else(|| CoreError::new(ErrorCode::NotFound, "missing sound"))?;
            Ok(Opened {
                bytes: Box::new(Bytes(Cursor::new(file))),
                arrived: None,
            })
        })
    }
}

struct Rig {
    rt: Arc<FakeRuntime>,
    audio: Arc<dyn AudioBackend>,
    sink: NullSink,
    ears: Arc<FakeEars>,
    library: Arc<Library>,
}

impl Rig {
    fn new(extra: impl IntoIterator<Item = (String, Vec<u8>)>) -> Self {
        let mut library = Library::default();
        library
            .files
            .insert("song".into(), wav(&sine(440.0, 0.5, 48_000), 48_000, 1).into());
        library
            .files
            .insert("click".into(), wav(&[0.75; 240], 24_000, 1).into());
        for (path, bytes) in extra {
            library.files.insert(path, bytes.into());
        }
        let rt = FakeRuntime::new();
        let sink = NullSink::with_format(rt.clone(), 48_000, 1);
        let library = Arc::new(library);
        let audio = RustAudio::new(rt.clone(), Box::new(sink.clone()), library.clone());
        let ears = FakeEars::new();
        audio.start(ears.clone());
        audio.set_dsp(DspSettings {
            volume: 1.0,
            ..Default::default()
        });
        Self {
            rt,
            audio,
            sink,
            ears,
            library,
        }
    }

    fn play(&self, name: &str) {
        self.audio.sound(name.into(), 1.0);
    }
}

fn song(id: u64) -> PlayItem {
    PlayItem {
        token: PlayToken(id),
        track: TrackId(id as i64),
        source: StreamSource::File { path: "song".into() },
        format: AudioFormat {
            codec: Codec::Wav,
            sample_rate_hz: Some(48_000),
            bit_depth: Some(16),
            channels: Some(1),
            bitrate_kbps: None,
        },
        gain: ReplayGain::default(),
        trim: Trim::default(),
        duration_ms: 500,
        album: None,
        mix: None,
    }
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0_f32, |p, x| p.max(x.abs()))
}

#[test]
fn starts_within_30_ms() {
    for state in ["cold", "playing", "paused", "closed"] {
        let rig = Rig::new([]);
        if state != "cold" {
            rig.audio.load(song(1), 0, true);
            rig.rt.advance_ms(100);
            if state != "playing" {
                rig.audio.pause();
                rig.rt.advance_ms(if state == "paused" { 100 } else { 10_100 });
            }
        }
        let before = if rig.sink.device().is_some() {
            rig.sink.recorded().len()
        } else {
            0
        };
        rig.ears.take();
        rig.play("click");
        rig.rt.advance_ms(30);
        let samples = rig.sink.recorded();
        let window = &samples[before..samples.len().min(before + 30 * 48)];
        assert!(peak(window) > 0.7, "late click when {state}");
        assert!(rig.ears.take().is_empty());
        if state != "playing" {
            assert!(!rig.audio.tap().expect("tap").latest(&mut [0.0; 64]).playing);
            rig.rt.advance_ms(10_100);
            assert!(rig.sink.device().is_none());
        }
    }
}

#[test]
fn music_stays_the_same() {
    let plain = Rig::new([]);
    let with = Rig::new([("voice".into(), wav(&[1.0; 12_000], 48_000, 1))]);
    for rig in [&plain, &with] {
        rig.audio.load(song(1), 0, true);
        rig.audio.preload_next(Some(song(2)));
        rig.rt.advance_ms(400);
    }
    let start = with.sink.recorded().len();
    with.play("voice");
    for rig in [&plain, &with] {
        rig.rt.advance_ms(150);
    }
    let events = with.ears.take();
    assert_eq!(events, plain.ears.take());
    assert!(events.iter().any(|e| matches!(
        e,
        AudioEvent::Position { ms: 500, .. } | AudioEvent::Position { ms: 250, .. }
    )));
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 500
    }));
    let mut a = [0.0; 2_048];
    let mut b = [0.0; 2_048];
    let info = plain.audio.tap().expect("tap").latest(&mut a);
    assert!(info.playing && info.written == 2_048);
    assert_eq!(info, with.audio.tap().expect("tap").latest(&mut b));
    assert_eq!(a, b);
    let mixed = with.sink.recorded();
    assert!(peak(&mixed[start..start + 30 * 48]) > 0.88);
    assert!(peak(&mixed) <= 0.891_251);
    for rig in [&plain, &with] {
        rig.rt.advance_ms(450);
    }
    assert_eq!(with.ears.take(), plain.ears.take());
    // Mixing a sound into what was already handed over may fetch one block of 10 ms earlier.
    let (with, plain) = (with.sink.recorded(), plain.sink.recorded());
    assert!(with.len().abs_diff(plain.len()) <= 480);
    let both = with.len().min(plain.len());
    assert!(both > 990 * 48);
    assert_eq!(&with[900 * 48..both], &plain[900 * 48..both]);
}

#[test]
fn eight_at_once() {
    let rig = Rig::new((1..=9).map(|i| {
        let mut samples = vec![i as f32 / 100.0; 24_000];
        samples[..960].fill(0.01);
        (i.to_string(), wav(&samples, 48_000, 1))
    }));
    for i in 1..=8 {
        rig.play(&i.to_string());
    }
    rig.rt.advance_ms(50);
    let last = || *rig.sink.recorded().last().expect("recorded");
    assert!((last() - 0.36).abs() < 0.001);
    rig.play("9");
    rig.rt.advance_ms(40);
    assert!((last() - 0.44).abs() < 0.001);
    rig.play("8");
    rig.rt.advance_ms(10);
    assert!((last() - 0.37).abs() < 0.001);
    rig.rt.advance_ms(30);
    assert!((last() - 0.44).abs() < 0.001);
    assert_eq!(rig.library.opens.load(Ordering::Relaxed), 9);
}

#[test]
fn bad_file_is_silence() {
    let mut big = wav(&[0.75; 480], 48_000, 1);
    big.resize(2 * 1024 * 1024 + 1, 0);
    let mut truncated = wav(&[0.75; 4_800], 48_000, 1);
    truncated.truncate(4_000);
    let rig = Rig::new([
        ("broken".into(), b"not a sound".to_vec()),
        ("truncated".into(), truncated),
        ("long".into(), wav(&[0.75; 80_001], 8_000, 1)),
        ("big".into(), big),
    ]);
    for name in ["missing", "broken", "truncated", "long", "big"] {
        rig.play(name);
        rig.rt.advance_ms(300);
        assert_eq!(peak(&rig.sink.recorded()), 0.0, "{name}");
        assert!(rig.ears.take().is_empty());
    }
    rig.play("click");
    rig.rt.advance_ms(30);
    assert!(peak(&rig.sink.recorded()) > 0.7);
}

#[test]
fn follows_volume_and_mute() {
    for (volume, muted, expected) in [(1.0, false, 0.375), (0.5, false, 0.046875), (1.0, true, 0.0)] {
        let rig = Rig::new([]);
        rig.audio.set_dsp(DspSettings {
            volume,
            muted,
            ..Default::default()
        });
        rig.audio.sound("click".into(), 0.5);
        rig.rt.advance_ms(30);
        let samples = rig.sink.recorded();
        assert!(!samples.is_empty());
        assert!((peak(&samples) - expected).abs() < 0.0001);
    }
}

#[test]
fn keeps_the_last_sixteen() {
    let rig = Rig::new((0..17).map(|i| (i.to_string(), wav(&[0.5; 480], 48_000, 1))));
    for i in (0..16).chain([0, 16, 0, 1]) {
        rig.play(&i.to_string());
        rig.rt.advance_ms(30);
    }
    assert_eq!(rig.library.opens.load(Ordering::Relaxed), 18);
}
