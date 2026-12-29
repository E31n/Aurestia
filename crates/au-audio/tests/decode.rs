//! The decoder gives clean samples, exact trims and sample-accurate seeks.
#![cfg(test)]

use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use au_audio::decode::{ByteSource, Decoded, Decoder, is_not_yet};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::{AudioFormat, Codec};
use au_testkit::audio_files::{fixture, sine};

#[path = "decode/multichannel.rs"]
mod multichannel;

struct MemorySource(Cursor<Vec<u8>>, bool);

impl MemorySource {
    fn boxed(bytes: Vec<u8>) -> Box<dyn ByteSource> {
        Box::new(Self(Cursor::new(bytes), false))
    }
}

impl Read for MemorySource {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl Seek for MemorySource {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.0.seek(from)
    }
}

impl ByteSource for MemorySource {
    fn len(&self) -> Option<u64> {
        (!self.1).then_some(self.0.get_ref().len() as u64)
    }

    fn is_live(&self) -> bool {
        self.1
    }
}

/// A hint whose values are plainly wrong; every field of [`Decoder::format`] must come from the file.
fn hint(codec: Codec) -> AudioFormat {
    AudioFormat {
        codec,
        sample_rate_hz: Some(8_000),
        bit_depth: Some(8),
        channels: Some(7),
        bitrate_kbps: Some(1),
    }
}

fn open_bytes(bytes: Vec<u8>, audio: AudioFormat) -> Result<Decoder, au_contracts::error::CoreError> {
    Decoder::open(MemorySource::boxed(bytes), audio)
}

fn open_fixture(name: &str, audio: AudioFormat) -> Decoder {
    let bytes = std::fs::read(fixture(name)).expect("fixture file can be read");
    open_bytes(bytes, audio).expect("fixture opens")
}

// An Opus stream with a WebM segment clock of 2 ms per tick. The audio track
// has no sample count. Only the first cluster header needs to have arrived.
fn webm_header(ticks: Option<f64>) -> Vec<u8> {
    fn element(id: &[u8], data: &[u8]) -> Vec<u8> {
        assert!(data.len() < 127);
        [id, &[0x80 | data.len() as u8], data].concat()
    }

    let mut bytes = element(b"\x1a\x45\xdf\xa3", b"\x42\x82\x84webm");
    bytes.extend_from_slice(b"\x18\x53\x80\x67\xff");
    let mut info = b"\x4d\x80\x81a\x57\x41\x81a\x2a\xd7\xb1\x83\x1e\x84\x80".to_vec();
    if let Some(ticks) = ticks {
        info.extend(element(b"\x44\x89", &ticks.to_be_bytes()));
    }
    bytes.extend(element(b"\x15\x49\xa9\x66", &info));
    let mut track = b"\xd7\x81\x01\x73\xc5\x81\x01\x83\x81\x02\x86\x86A_OPUS".to_vec();
    track.extend(element(b"\x63\xa2", b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0"));
    track.extend(element(b"\xe1", b"\x9f\x81\x02\xb5\x84\x47\x3b\x80\x00"));
    bytes.extend(element(b"\x16\x54\xae\x6b", &element(b"\xae", &track)));
    bytes.extend_from_slice(b"\x1f\x43\xb6\x75\xff\xe7\x81\x00");
    bytes
}

#[test]
fn webm_segment_time_is_available_before_eof_without_limiting_decoded_frames() {
    for (ticks, expected) in [(Some(91_125.0), Some(182_250)), (None, None), (Some(0.0), None)] {
        let bytes = Box::new(MemorySource(Cursor::new(webm_header(ticks)), true));
        let decoder = Decoder::open(bytes, hint(Codec::Opus)).expect("WebM header");
        assert_eq!(decoder.duration_ms(), expected);
        assert_eq!(decoder.frames(), None);
    }
}

fn decode_all(decoder: &mut Decoder) -> Vec<f32> {
    let channels = usize::from(decoder.format().channels.unwrap_or(1));
    let mut out = Vec::new();
    while let Decoded::Frames(frames) = decoder.next(&mut out).expect("decoding succeeds") {
        assert!(frames > 0, "an empty chunk is never reported");
    }
    assert_eq!(out.len() % channels, 0, "output holds whole frames");
    out
}

fn max_abs_diff(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len(), "lengths differ: {} against {}", a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(left, right)| (*left - *right).abs())
        .fold(0.0f32, f32::max)
}

#[test]
fn gapless_flac_is_sample_exact() {
    let mut first = open_fixture("sine-1.flac", hint(Codec::Flac));
    let format = first.format();
    assert_eq!(format.codec, Codec::Flac);
    assert_eq!(format.sample_rate_hz, Some(48_000));
    assert_eq!(format.channels, Some(1));
    assert_eq!(format.bit_depth, Some(16));
    assert_eq!(first.frames(), Some(72_000));
    let head = decode_all(&mut first);
    assert_eq!(head.len(), 72_000);

    let mut second = open_fixture("sine-2.flac", hint(Codec::Flac));
    assert_eq!(second.frames(), Some(72_000));
    let tail = decode_all(&mut second);
    assert_eq!(tail.len(), 72_000);

    let mut joined = head;
    joined.extend_from_slice(&tail);
    let original = sine(440.0, 3.0, 48_000);
    assert_eq!(joined.len(), original.len());
    let diff = max_abs_diff(&joined, &original);
    assert!(diff < 1e-4, "joined sine differs by {diff}");

    let mut hires = open_fixture("hires.flac", hint(Codec::Flac));
    let format = hires.format();
    assert_eq!(format.codec, Codec::Flac);
    assert_eq!(format.sample_rate_hz, Some(96_000));
    assert_eq!(format.channels, Some(1));
    assert_eq!(format.bit_depth, Some(24));
    assert_eq!(hires.frames(), Some(48_000));
    let decoded = decode_all(&mut hires);
    assert_eq!(decoded.len(), 48_000);
    let diff = max_abs_diff(&decoded, &sine(440.0, 0.5, 96_000));
    assert!(diff < 1e-4, "24 bit sine differs by {diff}");
}

#[test]
fn gapless_lossy() {
    let cases = [
        ("mp3", Codec::Mp3, Codec::Mp3),
        ("opus", Codec::Vorbis, Codec::Opus),
        ("ogg", Codec::Opus, Codec::Vorbis),
        ("m4a", Codec::Alac, Codec::Aac),
    ];
    for (extension, hint_codec, expected_codec) in cases {
        let mut first = open_fixture(&format!("sine-1.{extension}"), hint(hint_codec));
        let format = first.format();
        assert_eq!(format.codec, expected_codec, "{extension} codec is read from the file");
        assert_eq!(format.sample_rate_hz, Some(48_000), "{extension} sample rate");
        assert_eq!(format.channels, Some(1), "{extension} channels");
        assert_eq!(format.bit_depth, None, "{extension} is lossy");
        assert_eq!(first.frames(), Some(72_000), "{extension} half has 72 000 frames");
        let head = decode_all(&mut first);

        let mut second = open_fixture(&format!("sine-2.{extension}"), hint(hint_codec));
        let tail = decode_all(&mut second);
        let joined = head.len() + tail.len();
        let expected = 144_000i64;
        let one_ms = 48i64;
        assert!(
            (joined as i64 - expected).abs() <= one_ms,
            "{extension} joined length is {joined} frames instead of {expected}"
        );
    }
}

#[test]
fn seek_is_exact() {
    let cases = [
        ("flac", Codec::Flac, Codec::Flac),
        ("mp3", Codec::Mp3, Codec::Mp3),
        ("opus", Codec::Vorbis, Codec::Opus),
        ("ogg", Codec::Opus, Codec::Vorbis),
        ("m4a", Codec::Alac, Codec::Aac),
    ];
    let target_ms = 1_234u32;
    for (extension, hint_codec, expected_codec) in cases {
        let name = format!("sine-1.{extension}");
        let mut reference_decoder = open_fixture(&name, hint(hint_codec));
        assert_eq!(reference_decoder.format().codec, expected_codec);
        let reference = decode_all(&mut reference_decoder);
        let start = (usize::try_from(target_ms).expect("target fits") * 48_000) / 1000;
        assert!(start < reference.len(), "{extension} is long enough for the target");

        let mut seeked = open_fixture(&name, hint(hint_codec));
        let position = seeked.seek(target_ms).expect("seek succeeds");
        assert_eq!(position, target_ms, "{extension} reports the seek position");
        let after = decode_all(&mut seeked);
        assert_eq!(after.len(), reference.len() - start, "{extension} rest length");
        let diff = max_abs_diff(&after, &reference[start..]);
        let tolerance: f32 = if extension == "flac" { 1e-6 } else { 1e-5 };
        assert!(diff < tolerance, "{extension} seek differs by {diff}");
    }
}

#[test]
fn damaged_packets_are_skipped() {
    let original = std::fs::read(fixture("sine-1.mp3")).expect("fixture file can be read");
    let garbage_len = original.len() / 20;
    let split = original.len() / 2;
    let mut damaged = Vec::with_capacity(original.len() + garbage_len);
    damaged.extend_from_slice(&original[..split]);
    for index in 0..garbage_len {
        damaged.push((index as u8).wrapping_mul(37).wrapping_add(11));
    }
    damaged.extend_from_slice(&original[split..]);

    let mut decoder = open_bytes(damaged, hint(Codec::Mp3)).expect("damaged file opens");
    let samples = decode_all(&mut decoder);
    assert!(!samples.is_empty(), "damaged file still gives samples");
    assert!(
        samples.iter().all(|sample| sample.is_finite()),
        "all samples are finite"
    );
    assert!(samples.len() > 12_000, "most of the file still plays");
}

#[test]
fn unsupported_is_named() {
    let bytes = std::fs::read(fixture("sine-1.m4a")).expect("fixture file can be read");
    let asc = [0x11u8, 0x88, 0x56, 0xe5, 0x00];
    let offset = bytes
        .windows(asc.len())
        .position(|window| window == &asc[..])
        .expect("the fixture has one AudioSpecificConfig");
    let mut he_aac = bytes;
    // The sync extension's sbrPresentFlag is bit 32 of the config: the top bit of its last byte.
    he_aac[offset + 4] = 0x80;

    let error = match open_bytes(he_aac, hint(Codec::HeAac)) {
        Ok(_) => panic!("HE-AAC must not decode"),
        Err(error) => error,
    };
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(
        error.message.to_lowercase().contains("he-aac"),
        "error names HE-AAC: {}",
        error.message
    );
}

/// A stream of which the beginning and the end have arrived, and the middle not before `whole` says so.
struct Arriving {
    bytes: Cursor<&'static [u8]>,
    whole: Arc<AtomicBool>,
    broken: bool,
}

impl Read for Arriving {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let (at, len) = (self.bytes.position() as usize, self.bytes.get_ref().len());
        let missing = len / 2..len / 10 * 9;
        let some = match at {
            _ if self.whole.load(Ordering::Relaxed) => buffer.len(),
            at if at < missing.start => buffer.len().min(missing.start - at),
            at if at >= missing.end => buffer.len(),
            _ if self.broken => {
                return Err(io::Error::other(CoreError::new(
                    ErrorCode::Offline,
                    "the server is gone",
                )));
            }
            _ => return Err(io::ErrorKind::WouldBlock.into()),
        };
        self.bytes.read(&mut buffer[..some])
    }
}

impl Seek for Arriving {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.bytes.seek(to)
    }
}

impl ByteSource for Arriving {
    fn len(&self) -> Option<u64> {
        Some(self.bytes.get_ref().len() as u64)
    }

    fn is_live(&self) -> bool {
        false
    }
}

#[test]
fn a_late_stream_goes_on_at_the_same_frame() {
    // The fixtures in Ogg are too small for this: when such a file is opened, its last 64 KiB are read too.
    for (name, codec) in [("sine-1.flac", Codec::Flac), ("hires.flac", Codec::Flac)] {
        let file: &'static [u8] = Box::leak(std::fs::read(fixture(name)).unwrap().into_boxed_slice());
        let whole = decode_all(&mut open_fixture(name, hint(codec)));
        let whole_stream = Arc::new(AtomicBool::new(false));
        let open = |broken| {
            let bytes = Cursor::new(file);
            let whole = whole_stream.clone();
            Decoder::open(Box::new(Arriving { bytes, whole, broken }), hint(codec))
                .unwrap_or_else(|error| panic!("{name}: {error}"))
        };
        let run = |decoder: &mut Decoder, samples: &mut Vec<f32>| loop {
            match decoder.next(samples) {
                Ok(Decoded::Frames(_)) => {}
                Ok(Decoded::End) => break None,
                Err(error) => break Some(error),
            }
        };
        let mut decoder = open(false);
        let mut samples = Vec::new();
        let late = run(&mut decoder, &mut samples).expect("half of the file is missing");
        assert!(is_not_yet(&late), "{name}: {late:?}");
        assert!(!samples.is_empty() && samples.len() < whole.len(), "{name}");

        whole_stream.store(true, Ordering::Relaxed);
        let channels = usize::from(decoder.format().channels.unwrap());
        decoder.seek_frame((samples.len() / channels) as u64).unwrap();
        assert_eq!(run(&mut decoder, &mut samples), None, "{name}");
        assert_eq!(samples.len(), whole.len(), "{name}");
        let worst = samples
            .iter()
            .zip(&whole)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(worst < 1e-4, "{name}: {worst}");

        // What a stream says about itself comes out as it is.
        whole_stream.store(false, Ordering::Relaxed);
        let error = run(&mut open(true), &mut Vec::new()).expect("it breaks off");
        assert_eq!(error.code, ErrorCode::Offline, "{name}");
    }
}

fn mp3_with_reported_count(count: u32) -> Vec<u8> {
    let mut bytes = std::fs::read(fixture("sine-1.mp3")).unwrap();
    let info = bytes.windows(4).position(|w| w == b"Info" || w == b"Xing").unwrap();
    bytes[info + 8..info + 12].copy_from_slice(&count.to_be_bytes());
    bytes
}

#[test]
fn mp3_uses_the_frame_index_even_when_the_header_count_is_wrong() {
    for count in [0, 8, 500] {
        let mut decoder = open_bytes(mp3_with_reported_count(count), hint(Codec::Mp3)).unwrap();
        assert_eq!(decoder.frames(), Some(72_000));
        assert_eq!(decode_all(&mut decoder).len(), 72_000);
        decoder.seek_frame(71_000).unwrap();
        assert_eq!(decode_all(&mut decoder).len(), 1_000);
    }
}

#[test]
fn streaming_mp3_plays_to_eof_and_trims_only_the_real_padding() {
    let expected = decode_all(&mut open_fixture("sine-1.mp3", hint(Codec::Mp3)));
    for count in [0, 8, 64, 500] {
        let source = MemorySource(Cursor::new(mp3_with_reported_count(count)), true);
        let mut decoder = Decoder::open(Box::new(source), hint(Codec::Mp3)).unwrap();
        assert_eq!(decoder.frames(), None);
        let samples = decode_all(&mut decoder);
        assert_eq!(samples.len(), 72_000);
        assert!(max_abs_diff(&samples, &expected) < 1e-5);
    }
}
