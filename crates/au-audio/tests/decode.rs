//! The decoder gives clean samples, exact trims and sample-accurate seeks.

use std::io::{self, Cursor, Read, Seek, SeekFrom};

use au_audio::decode::{ByteSource, Decoded, Decoder};
use au_contracts::error::ErrorCode;
use au_contracts::model::{AudioFormat, Codec};
use au_testkit::audio_files::{fixture, sine};

struct MemorySource(Cursor<Vec<u8>>);

impl MemorySource {
    fn boxed(bytes: Vec<u8>) -> Box<dyn ByteSource> {
        Box::new(Self(Cursor::new(bytes)))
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
        Some(self.0.get_ref().len() as u64)
    }

    fn is_live(&self) -> bool {
        false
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

fn decode_all(decoder: &mut Decoder) -> Vec<f32> {
    let channels = usize::from(decoder.format().channels.unwrap_or(1));
    let mut out = Vec::new();
    loop {
        match decoder.next(&mut out).expect("decoding succeeds") {
            Decoded::Frames(frames) => assert!(frames > 0, "an empty chunk is never reported"),
            Decoded::End => break,
        }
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
