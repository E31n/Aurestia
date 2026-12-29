//! Playback through the real memory sink, with the same clock for the player and the device.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;

use au_audio::backend::RustAudio;
use au_audio::bytes::{Arrived, ByteOpener, Files, Opened};
use au_audio::decode::{ByteSource, Decoded, Decoder};
use au_audio::output::{NullSink, OutputDevice, Resampler, Sink};
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, PlayItem, PlayToken, Span};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, Runtime};
use au_dsp::chain::{LengthNode, Moved};
use au_testkit::audio_files::{fixture, sine, wav};
use au_testkit::{FakeEars, FakeRuntime};
use tokio::sync::watch;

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

fn reference(id: u64) -> Vec<f32> {
    let item = song(id);
    let file = FakeRuntime::new()
        .block_on(Files.open(item.source))
        .expect("local fixture");
    let mut decoder = Decoder::open(file.bytes, item.format).expect("opens");
    let mut pcm = Vec::new();
    while let Decoded::Frames(_) = decoder.next(&mut pcm).expect("complete fixture") {}
    assert_eq!(pcm.len(), 72_000);
    pcm
}

fn matches_pcm(got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len());
    for (frame, (&actual, &expected)) in got.iter().zip(want).enumerate() {
        assert!(
            (actual - expected).abs() < 1e-3,
            "frame {frame}: got {actual}, want {expected}"
        );
    }
}

struct Rig {
    clock: Arc<FakeRuntime>,
    device: NullSink,
    audio: Arc<dyn AudioBackend>,
    ears: Arc<FakeEars>,
}

impl Rig {
    fn new() -> Self {
        Self::with(|rt, sink| RustAudio::new(rt, sink, Arc::new(Files)))
    }

    fn with(make: impl FnOnce(Arc<FakeRuntime>, Box<dyn Sink>) -> Arc<dyn AudioBackend>) -> Self {
        let clock = FakeRuntime::new();
        let device = NullSink::with_format(clock.clone(), 48_000, 1);
        let audio = make(clock.clone(), Box::new(device.clone()));
        let ears = FakeEars::new();
        audio.start(ears.clone());
        audio.set_dsp(DspSettings {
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
fn gapless_through_the_pipeline() {
    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    rig.audio.preload_next(Some(song(2)));
    let early = rig.after(1_499);
    assert!(early.iter().any(|e| matches!(
        e,
        AudioEvent::Loaded {
            token: PlayToken(1),
            duration_ms: 1500,
            ..
        }
    )));
    assert!(
        !early
            .iter()
            .any(|e| matches!(e, AudioEvent::Advanced { .. } | AudioEvent::Ended { .. }))
    );
    assert!(rig.after(1).contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_500
    }));
    assert!(rig.after(1_500).contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500
    }));
    let output = rig.device.recorded();
    matches_pcm(&output[..144_000], &[reference(1), reference(2)].concat());
    matches_pcm(&output[..144_000], &sine(440.0, 3.0, 48_000));
    assert_eq!(rig.device.underruns(), 0);
}

#[test]
fn gapless_across_sample_rates() {
    // Change the rate of the first fixture only. Keep the source and device clocks distinct.
    let mut rate = Resampler::new(48_000, 44_100, 1);
    let mut converted = Vec::new();
    rate.process(&reference(1), &mut converted);
    rate.process(&[0.0; 2_048], &mut converted);
    let first = &converted[rate.latency_frames()..][..66_150];
    let bytes = Memory {
        file: wav(first, 44_100, 1).into(),
        arrived: None,
    };
    let rig = Rig::with(|rt, sink| RustAudio::new(rt, sink, Arc::new(bytes)));
    let mut item = song(1);
    item.source = StreamSource::Blob { key: "44k".into() };
    item.format.codec = Codec::Wav;
    rig.audio.load(item, 0, true);
    rig.audio.preload_next(Some(song(2)));
    let events = rig.after(3_000);
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_500
    }));
    let output = rig.device.recorded();
    let join = &output[71_000..73_000];
    assert!(join.windows(2).all(|p| (p[1] - p[0]).abs() < 0.04));
    assert!(join.chunks(100).all(|w| w.iter().any(|sample| sample.abs() > 0.4)));
    matches_pcm(&output[72_000..144_000], &reference(2));
    assert_eq!(rig.device.underruns(), 0);
}

#[test]
fn seek_is_fast_and_exact() {
    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    rig.after(110);
    let reference = reference(1);
    for (seq, ms) in [(1, 677), (2, 311), (3, 1_137)] {
        let before = rig.device.recorded().len();
        let started = rig.clock.mono_ms();
        rig.audio.seek(PlayToken(1), ms, seq);
        rig.clock.advance_ms(70);
        // The sink blends the old and new for precisely the first five milliseconds.
        let output = rig.device.recorded();
        let new = &output[before + 240..];
        assert!(new.len() >= 48 * 50 && rig.clock.mono_ms() - started < 80);
        matches_pcm(new, &reference[ms as usize * 48 + 240..][..new.len()]);
        let positions: Vec<_> = rig
            .after(200)
            .into_iter()
            .filter_map(|event| match event {
                AudioEvent::Position {
                    token: PlayToken(1),
                    seq,
                    ms,
                    ..
                } => Some((seq, ms)),
                _ => None,
            })
            .collect();
        assert!(!positions.is_empty());
        assert!(
            positions
                .iter()
                .all(|&(tag, at)| tag == seq && (ms..=ms + 270).contains(&at))
        );
    }
}

#[test]
fn stale_tokens_never_appear() {
    let rig = Rig::new();
    let mut seed = 73_u32;
    let mut token = 1;
    let mut seq = 0;
    rig.audio.load(song(token), 0, true);
    rig.clock.advance_ms(1);
    for _ in 0..200 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        match seed % 3 {
            0 => {
                seq += 1;
                rig.audio.seek(PlayToken(token), seed % 1_490, seq);
            }
            n => {
                if n == 2 {
                    rig.audio.stop();
                }
                token += 1;
                seq = 0;
                rig.audio.load(song(token), seed % 1_000, true);
            }
        }
        rig.clock.advance_ms(u64::from(seed % 31));
    }
    let mut loaded = PlayToken(0);
    for event in rig.after(2_000) {
        match event {
            AudioEvent::Loaded { token, .. } => {
                assert!(token > loaded);
                loaded = token;
            }
            AudioEvent::Position { token, .. }
            | AudioEvent::Started { token }
            | AudioEvent::Paused { token }
            | AudioEvent::Ended { token, .. }
            | AudioEvent::Waiting { token, .. }
            | AudioEvent::Buffered { token, .. }
            | AudioEvent::Stored { token, .. } => assert_eq!(token, loaded),
            _ => panic!("unexpected event {event:?}"),
        }
    }
    assert_eq!(loaded, PlayToken(token));
}

/// It is heard without another load, and a source does not always say how long its songs are.
#[test]
fn the_next_song_tells_its_length_too() {
    let rig = Rig::new();
    let unknown = |id| {
        let mut item = song(id);
        item.duration_ms = 0;
        item
    };
    rig.audio.load(unknown(1), 0, true);
    rig.audio.preload_next(Some(unknown(2)));
    let events = rig.after(1_000);
    for id in [1, 2] {
        let told = events.iter().filter(
            |event| matches!(event, AudioEvent::Loaded { token: PlayToken(of), duration_ms: 1_500, .. } if *of == id),
        );
        assert_eq!(told.count(), 1, "song {id}");
    }
}

#[test]
fn preload_can_be_replaced() {
    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    let mut original = song(3);
    original.trim.start_ms = 107;
    rig.audio.preload_next(Some(original));
    rig.clock.advance_ms(500);
    rig.audio.preload_next(Some(song(2)));
    let events = rig.after(2_500);
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_500
    }));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::Advanced { to: PlayToken(3), .. }))
    );
    matches_pcm(&rig.device.recorded()[72_000..144_000], &reference(2));
}

#[test]
fn loop_range_repeats_exactly() {
    let rig = Rig::new();
    rig.audio.load(song(1), 103, true);
    rig.audio.set_loop(Some(Span {
        start_ms: 103,
        end_ms: 340,
    }));
    let events = rig.after(2_370);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::Ended { .. } | AudioEvent::Failed { .. }))
    );
    let reference = reference(1);
    matches_pcm(
        &rig.device.recorded()[..2_370 * 48],
        &reference[103 * 48..340 * 48].repeat(10),
    );
}

#[test]
fn a_seek_belongs_to_a_song() {
    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    rig.audio.preload_next(Some(song(2)));
    assert!(
        rig.after(1_510)
            .iter()
            .any(|e| matches!(e, AudioEvent::Advanced { .. }))
    );
    rig.audio.seek(PlayToken(1), 877, 12);
    let events = rig.after(1_490);
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500
    }));
    assert!(!events.iter().any(|e| matches!(e, AudioEvent::Position { seq: 12, .. })));
    matches_pcm(&rig.device.recorded()[72_000..144_000], &reference(2));
}

struct Memory {
    file: Arc<[u8]>,
    arrived: Option<watch::Receiver<Arrived>>,
}

impl ByteOpener for Memory {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        if !matches!(source, StreamSource::Blob { .. }) {
            return Files.open(source);
        }
        let bytes = Box::new(Partial {
            cursor: Cursor::new(self.file.clone()),
            arrived: self.arrived.clone(),
        });
        let arrived = self.arrived.clone();
        Box::pin(async move { Ok(Opened { bytes, arrived }) })
    }
}

struct Partial {
    cursor: Cursor<Arc<[u8]>>,
    arrived: Option<watch::Receiver<Arrived>>,
}

impl Read for Partial {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let at = self.cursor.position();
        let mut n = out.len();
        if let Some(rx) = &self.arrived
            && at < self.cursor.get_ref().len() as u64
        {
            let available = rx.borrow();
            let range = available
                .parts
                .iter()
                .find(|p| p.contains(&at))
                .ok_or(io::ErrorKind::WouldBlock)?;
            n = n.min((range.end - at) as usize);
        }
        self.cursor.read(&mut out[..n])
    }
}

impl Seek for Partial {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.cursor.seek(to)
    }
}

impl ByteSource for Partial {
    fn len(&self) -> Option<u64> {
        // Match StreamBytes. Advertising a length before the tail arrives
        // makes the decoder seek to an unavailable footer during probing.
        let len = self.cursor.get_ref().len() as u64;
        if let Some(rx) = &self.arrived
            && !rx
                .borrow()
                .parts
                .iter()
                .any(|p| p.start <= len.saturating_sub(160) && p.end == len)
        {
            return None;
        }
        Some(len)
    }

    fn is_live(&self) -> bool {
        false
    }
}

#[test]
fn a_late_stream_waits_and_goes_on() {
    let file = std::fs::read(fixture("sine-1.flac")).expect("fixture");
    let len = file.len() as u64;
    let (tx, rx) = watch::channel(Arrived {
        parts: vec![0..len / 2, len / 10 * 9..len],
        len: Some(len),
        duration_ms: Some(9_000),
        stored: Some("incomplete.flac".into()),
        finishing: false,
    });
    let bytes = Memory {
        file: file.into(),
        arrived: Some(rx),
    };
    let rig = Rig::with(|rt, sink| RustAudio::new(rt, sink, Arc::new(bytes)));
    let mut item = song(1);
    item.source = StreamSource::Blob { key: "partial".into() };
    rig.audio.load(item, 0, true);
    let early = rig.after(100);
    assert!(!early.iter().any(|e| matches!(e, AudioEvent::Stored { .. })));
    assert!(!early.iter().any(|e| matches!(e, AudioEvent::Waiting { on: true, .. })));
    assert!(early.iter().any(|e| matches!(e, AudioEvent::Buffered { spans, .. }
        if spans.len() == 2 && spans[0].start_ms == 0 && spans[0].end_ms < spans[1].start_ms && spans[1].end_ms == 1_500)));
    let stalled = rig.after(1_500);
    assert_eq!(
        stalled
            .iter()
            .filter(|e| matches!(e, AudioEvent::Waiting { on: true, .. }))
            .count(),
        1
    );
    let before = rig.device.recorded();
    let cut = before
        .iter()
        .rposition(|s| *s != 0.0)
        .expect("some music before the hole")
        + 1;
    assert!((1..72_000).contains(&cut));
    let want = reference(1);
    matches_pcm(&before[..cut], &want[..cut]);
    let all = Arrived {
        parts: std::iter::once(0..len).collect(),
        len: Some(len),
        duration_ms: Some(9_000),
        stored: Some("local.flac".into()),
        finishing: false,
    };
    tx.send(all.clone()).expect("stream still open");
    let mut later = rig.after(300);
    tx.send(all).expect("still decoding");
    later.extend(rig.after(1_600));
    assert!(later.contains(&AudioEvent::Waiting {
        token: PlayToken(1),
        on: false
    }));
    assert!(later.contains(&AudioEvent::Ended {
        token: PlayToken(1),
        heard_ms: 1_500
    }));
    assert_eq!(
        later
            .iter()
            .filter(|e| matches!(e, AudioEvent::Stored { path, .. } if path == "local.flac"))
            .count(),
        1
    );
    assert!(later.iter().any(|e| matches!(e, AudioEvent::Buffered { spans, .. }
        if spans == &[Span { start_ms: 0, end_ms: 1_500 }])));
    assert!(
        !early
            .iter()
            .chain(&stalled)
            .chain(&later)
            .any(|e| matches!(e, AudioEvent::Paused { .. } | AudioEvent::Failed { .. }))
    );
    let out = rig.device.recorded();
    let end = out.iter().rposition(|s| *s != 0.0).expect("resumed") + 1;
    let resume = end - (want.len() - cut);
    assert!(resume >= before.len());
    assert!(out[cut..resume].iter().all(|&s| s == 0.0));
    matches_pcm(&out[resume..end], &want[cut..]);
}

// Give the decoder half a second, then another quarter second, then the rest.
// Keep the sender alive like a download that has delivered its final bytes.
fn two_stream_gaps(first_refill_ms: u64) -> (Rig, watch::Sender<Arrived>) {
    let file = wav(&vec![0.25; 72_000], 48_000, 1);
    let len = file.len() as u64;
    let through = |frames: u64| Arrived {
        parts: std::iter::once(0..44 + 2 * frames).collect(),
        len: Some(len),
        duration_ms: None,
        stored: None,
        finishing: false,
    };
    let (tx, rx) = watch::channel(through(24_000));
    let bytes = Memory {
        file: file.into(),
        arrived: Some(rx),
    };
    let rig = Rig::with(|rt, sink| RustAudio::new(rt, sink, Arc::new(bytes)));
    let mut item = song(1);
    item.source = StreamSource::Blob { key: "gaps".into() };
    item.format.codec = Codec::Wav;
    rig.audio.load(item, 0, true);
    let waiting = |events: Vec<AudioEvent>| {
        events
            .into_iter()
            .filter_map(|e| match e {
                AudioEvent::Waiting { on, .. } => Some(on),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(waiting(rig.after(first_refill_ms)), [true]);
    tx.send(through(36_000)).expect("first refill");
    assert_eq!(waiting(rig.after(600)), [false, true]);
    tx.send(through(72_000)).expect("last refill");
    (rig, tx)
}

#[test]
fn a_second_quick_underrun_holds_the_song_for_five_device_seconds() {
    let (rig, _tx) = two_stream_gaps(600);
    let before = rig.device.recorded();
    let cut = before.iter().rposition(|&s| s != 0.0).expect("second burst") + 1;
    let mut positions = Vec::new();
    for event in rig.after(4_000) {
        match event {
            AudioEvent::Position { ms, heard_ms, .. } => positions.push((ms, heard_ms)),
            AudioEvent::Waiting { .. } | AudioEvent::Ended { .. } => panic!("early transition {event:?}"),
            _ => {}
        }
    }
    assert!(positions.len() > 1 && positions.iter().all(|&p| p == positions[0]));
    let later = rig.after(2_500);
    assert!(later.contains(&AudioEvent::Waiting {
        token: PlayToken(1),
        on: false
    }));
    assert!(later.contains(&AudioEvent::Ended {
        token: PlayToken(1),
        heard_ms: 1_500
    }));
    let out = rig.device.recorded();
    assert_eq!(out[cut..].iter().position(|&s| s != 0.0), Some(5 * 48_000));
    assert_eq!(out.iter().filter(|&&s| s != 0.0).count(), 72_000);
}

#[test]
fn distant_underruns_resume_as_soon_as_the_data_arrives() {
    let (rig, _tx) = two_stream_gaps(1_600);
    assert!(rig.after(300).contains(&AudioEvent::Waiting {
        token: PlayToken(1),
        on: false
    }));
}

#[test]
fn seeking_during_recovery_plays_the_new_position_promptly() {
    let (rig, _tx) = two_stream_gaps(600);
    rig.after(300);
    let before = rig.device.recorded().len();
    rig.audio.seek(PlayToken(1), 1_000, 1);
    let events = rig.after(100);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::Position { seq: 1, ms: 1_000, .. }))
    );
    assert!(rig.device.recorded()[before..].iter().any(|&s| s > 0.1));
}

#[test]
fn pause_during_recovery_does_not_fade_in_the_held_audio() {
    let (rig, _tx) = two_stream_gaps(600);
    rig.after(300);
    let before = rig.device.recorded().len();
    rig.audio.pause();
    assert!(rig.after(300).contains(&AudioEvent::Paused { token: PlayToken(1) }));
    assert!(rig.device.recorded()[before..].iter().all(|&s| s == 0.0));
    rig.audio.play();
    rig.after(100);
    assert!(rig.device.recorded()[before..].iter().any(|&s| s > 0.1));
}

#[test]
fn press_play_after_a_lost_output() {
    let rig = Rig::new();
    let old = rig.device.devices().remove(0);
    let spare = OutputDevice {
        key: "dev:spare".into(),
        ..old.clone()
    };
    rig.audio.set_output(Some(old.key.clone()));
    rig.audio.load(song(1), 0, true);
    rig.clock.advance_ms(100);
    assert_eq!(rig.device.device(), Some(old.key.clone()));
    rig.device.set_devices(vec![spare.clone()]);
    let lost = rig.after(500);
    assert_eq!(rig.device.device(), None);
    assert!(lost.contains(&AudioEvent::Paused { token: PlayToken(1) }));
    assert!(lost.contains(&AudioEvent::OutputLost { device: old.key }));
    assert!(lost.contains(&AudioEvent::OutputsChanged {
        devices: vec![spare.clone()]
    }));
    assert_eq!(rig.audio.outputs(), vec![spare.clone()]);
    rig.audio.play();
    let events = rig.after(100);
    assert!(events.contains(&AudioEvent::Started { token: PlayToken(1) }));
    assert_eq!(rig.device.device(), Some(spare.key));
    matches_pcm(&rig.device.recorded()[..4_800], &reference(1)[4_800..9_600]);
}

// The two actual length nodes pass everything through until DSP-04 and DSP-05.
struct Ratio {
    used: usize,
    made: usize,
    skip: usize,
}

impl LengthNode for Ratio {
    fn configure(&mut self, _: &DspSettings, _: u32, channels: usize) {
        assert_eq!(channels, 2);
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        if self.skip > 0 {
            let used = self.skip.min(input.len() / 2);
            self.skip -= used;
            return Moved { used, made: 0 };
        }
        let count = (input.len() / (2 * self.used)).min(output.len() / (2 * self.made));
        let made = count * self.made;
        for (i, frame) in output.as_chunks_mut::<2>().0.iter_mut().take(made).enumerate() {
            let at = i * self.used / self.made * 2;
            frame.copy_from_slice(&input[at..at + 2]);
        }
        Moved {
            used: count * self.used,
            made,
        }
    }

    fn finish(&mut self, _: &mut [f32]) -> usize {
        0
    }
    fn delay_frames(&self) -> usize {
        0
    }
    fn reset(&mut self) {}
}

fn ratio(used: usize, made: usize, skip: usize) -> Rig {
    Rig::with(|rt, sink| {
        RustAudio::with_length_nodes(
            rt,
            sink,
            Arc::new(Files),
            Box::new(Ratio { used: 1, made: 1, skip }),
            Box::new(Ratio { used, made, skip: 0 }),
        )
    })
}

#[test]
fn heard_counts_every_frame_once() {
    for (rig, heard) in [
        (Rig::new(), 60_000),
        (ratio(1, 2, 0), 30_000),
        (ratio(2, 1, 0), 120_000),
    ] {
        rig.audio.load(song(1), 0, true);
        rig.audio.set_loop(Some(Span {
            start_ms: 0,
            end_ms: 1_000,
        }));
        let events = rig.after(60_000);
        assert!(events.contains(&AudioEvent::Position {
            token: PlayToken(1),
            seq: 0,
            ms: 0,
            at_mono_ms: 60_000,
            heard_ms: heard
        }));
        assert_eq!(rig.device.underruns(), 0);
    }
    let rig = ratio(1, 2, 4_800);
    rig.audio.load(song(1), 0, true);
    rig.audio.preload_next(Some(song(2)));
    let events = rig.after(2_800);
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_400
    }));
    assert!(rig.after(3_000).contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500
    }));

    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    rig.clock.advance_ms(500);
    rig.audio.pause();
    rig.clock.advance_ms(3_000);
    rig.audio.seek(PlayToken(1), 1_400, 1);
    rig.clock.advance_ms(500);
    rig.audio.play();
    assert!(rig.after(150).contains(&AudioEvent::Ended {
        token: PlayToken(1),
        heard_ms: 630
    }));
}

#[test]
fn tap_returns_what_is_heard() {
    let rig = Rig::new();
    let tap = rig.audio.tap().expect("desktop tap");
    let mut recent = [0.0; 1_024];
    assert!(!tap.latest(&mut recent).playing);
    rig.audio.load(song(1), 0, true);
    for _ in 0..12 {
        rig.clock.advance_ms(87);
        let info = tap.latest(&mut recent);
        assert!(info.playing);
        assert_eq!(info.sample_rate_hz, 48_000);
        assert_eq!(info.written as usize, recent.len());
        let out = rig.device.recorded();
        let now = rig.clock.mono_ms() as usize * 48;
        assert!((0..48 * 50).any(|lag| recent == out[now - lag - recent.len()..now - lag]));
    }
    rig.audio.pause();
    rig.clock.advance_ms(100);
    assert!(!tap.latest(&mut recent).playing);
}

#[test]
fn tap_does_not_care_about_the_volume() {
    let heard = |settings: DspSettings| {
        let rig = Rig::new();
        rig.audio.set_dsp(settings);
        rig.audio.load(song(1), 0, true);
        rig.clock.advance_ms(500);
        let mut recent = [0.0; 1_024];
        assert!(rig.audio.tap().expect("desktop tap").latest(&mut recent).playing);
        recent
    };
    let full = heard(DspSettings::default());
    assert!(full.iter().any(|s| s.abs() > 0.1));
    let muted = DspSettings {
        muted: true,
        ..Default::default()
    };
    let quiet = DspSettings {
        volume: 0.1,
        ..Default::default()
    };
    assert_eq!(full, heard(muted));
    assert_eq!(full, heard(quiet));
}

#[test]
fn pause_fades() {
    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    rig.clock.advance_ms(200);
    let at = rig.device.recorded().len();
    rig.audio.pause();
    let events = rig.after(100);
    assert!(events.contains(&AudioEvent::Paused { token: PlayToken(1) }));
    let out = rig.device.recorded();
    let fade = &out[at..at + 30 * 48];
    assert!(fade.windows(2).all(|p| (p[0] - p[1]).abs() < 0.04));
    let want = reference(1);
    for (i, &sample) in fade.iter().enumerate().skip(240) {
        let expected = want[200 * 48 + i] * (1.0 - i as f32 / fade.len() as f32);
        assert!((sample - expected).abs() < 1e-3, "fade frame {i}");
    }
    assert!(out[at + 30 * 48..].iter().all(|&s| s == 0.0));
    rig.clock.advance_ms(9_900);
    assert_eq!(rig.device.device(), None);
    rig.audio.play();
    rig.clock.advance_ms(100);
    matches_pcm(&rig.device.recorded()[..4_800], &want[230 * 48..330 * 48]);
}

// Delay one frame, including over a song boundary. Only finish() can give back the very last one.
#[derive(Default)]
struct Delayed(Option<[f32; 2]>);

impl LengthNode for Delayed {
    fn configure(&mut self, _: &DspSettings, _: u32, _: usize) {}

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        let out = output.as_chunks_mut::<2>().0;
        let used = (input.len() / 2).min(out.len());
        let mut made = 0;
        for &frame in &input.as_chunks::<2>().0[..used] {
            if let Some(previous) = self.0.replace(frame) {
                out[made] = previous;
                made += 1;
            }
        }
        Moved { used, made }
    }

    fn finish(&mut self, output: &mut [f32]) -> usize {
        let Some(frame) = self.0.take() else { return 0 };
        output[..2].copy_from_slice(&frame);
        1
    }

    fn delay_frames(&self) -> usize {
        usize::from(self.0.is_some())
    }

    fn reset(&mut self) {
        self.0 = None;
    }
}

#[test]
fn both_delay_lines_survive_the_join_and_drain_at_the_end() {
    let rig = Rig::with(|rt, sink| {
        RustAudio::with_length_nodes(
            rt,
            sink,
            Arc::new(Files),
            Box::<Delayed>::default(),
            Box::<Delayed>::default(),
        )
    });
    let mut first = song(1);
    first.trim = Trim {
        start_ms: 107,
        end_ms: Some(841),
    };
    rig.audio.load(first, 0, true);
    rig.audio.preload_next(Some(song(2)));
    let events = rig.after(2_240);
    assert!(events.contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 734
    }));
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 1_500
    }));
    let mut want = reference(1)[107 * 48..841 * 48].to_vec();
    want.extend(reference(2));
    matches_pcm(&rig.device.recorded()[..want.len()], &want);
}

#[test]
fn a_bad_preload_fails_early_and_can_be_replaced() {
    let rig = Rig::new();
    rig.audio.load(song(1), 0, true);
    let mut bad = song(3);
    bad.source = StreamSource::Blob { key: "missing".into() };
    rig.audio.preload_next(Some(bad));
    let events = rig.after(20);
    assert!(events.iter().any(|e| matches!(
        e,
        AudioEvent::Failed {
            token: PlayToken(3),
            ..
        }
    )));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::Paused { .. } | AudioEvent::Ended { .. }))
    );
    rig.audio.preload_next(Some(song(2)));
    assert!(rig.after(2_980).contains(&AudioEvent::Advanced {
        from: PlayToken(1),
        to: PlayToken(2),
        heard_ms: 1_500,
    }));
    matches_pcm(
        &rig.device.recorded()[..144_000],
        &[reference(1), reference(2)].concat(),
    );
}

#[test]
fn stereo_is_folded_down_or_padded_at_the_device() {
    let source = reference(1);
    let stereo: Vec<_> = source.iter().flat_map(|&left| [left, -left * 0.5]).collect();
    for channels in [1, 2, 6] {
        let clock = FakeRuntime::new();
        let device = NullSink::with_format(clock.clone(), 48_000, channels);
        let bytes = Memory {
            file: wav(&stereo, 48_000, 2).into(),
            arrived: None,
        };
        let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(bytes));
        audio.start(FakeEars::new());
        audio.set_dsp(DspSettings {
            volume: 1.0,
            ..Default::default()
        });
        let mut item = song(1);
        item.source = StreamSource::Blob { key: "stereo".into() };
        item.format.codec = Codec::Wav;
        audio.load(item, 0, true);
        clock.advance_ms(100);
        let out = device.recorded();
        assert!(out.len() >= 4_800 * channels);
        for (frame, &left) in out.chunks_exact(channels).zip(&source) {
            if channels == 1 {
                matches_pcm(frame, &[left * 0.25]);
            } else {
                matches_pcm(&frame[..2], &[left, -left * 0.5]);
                assert!(frame[2..].iter().all(|&s| s == 0.0));
            }
        }
    }
}

#[test]
fn the_first_song_can_choose_the_output_rate() {
    let clock = FakeRuntime::new();
    let device = NullSink::new(clock.clone());
    let mut advertised = device.devices();
    advertised[0].sample_rate_hz = Some(48_000);
    device.set_devices(advertised);
    let audio = RustAudio::new(clock.clone(), Box::new(device.clone()), Arc::new(Files));
    let ears = FakeEars::new();
    audio.start(ears.clone());
    let mut item = song(1);
    item.source = StreamSource::File {
        path: fixture("hires.flac").to_string_lossy().into_owned(),
    };
    audio.load(item, 0, false);
    clock.advance_ms(100);
    assert_eq!(device.device(), None);
    audio.play();
    clock.advance_ms(100);
    let tap = audio.tap().expect("native tap");
    assert_eq!(tap.latest(&mut [0.0; 32]).sample_rate_hz, 96_000);
    assert_eq!(audio.outputs()[0].sample_rate_hz, Some(96_000));
    assert!(ears.take().iter().any(|event| matches!(event,
        AudioEvent::OutputsChanged { devices } if devices[0].sample_rate_hz == Some(96_000))));
    assert!(device.recorded().len() >= 2 * 9_600);
    clock.advance_ms(400);
    assert!(ears.take().contains(&AudioEvent::Ended {
        token: PlayToken(1),
        heard_ms: 500
    }));
}

struct SlowOpen(Arc<dyn Runtime>);

impl ByteOpener for SlowOpen {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        let delay = self.0.sleep_ms(100);
        Box::pin(async move {
            delay.await;
            Files.open(source).await
        })
    }
}

#[test]
fn waiting_for_an_open_does_not_block_a_new_seek() {
    let rig = Rig::with(|rt, sink| RustAudio::new(rt.clone(), sink, Arc::new(SlowOpen(rt))));
    rig.audio.load(song(1), 0, true);
    let early = rig.after(50);
    assert_eq!(
        early,
        vec![AudioEvent::Waiting {
            token: PlayToken(1),
            on: true
        }]
    );
    rig.audio.seek(PlayToken(1), 400, 1);
    let events = rig.after(350);
    assert!(events.contains(&AudioEvent::Waiting {
        token: PlayToken(1),
        on: false
    }));
    assert!(events.contains(&AudioEvent::Position {
        token: PlayToken(1),
        seq: 1,
        ms: 650,
        at_mono_ms: 350,
        heard_ms: 250,
    }));
    matches_pcm(&rig.device.recorded()[..4_800], &reference(1)[400 * 48..500 * 48]);
}
