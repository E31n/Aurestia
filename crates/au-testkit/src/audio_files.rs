//! Sound for tests: made on the spot, or from the files that `fixtures/make.sh` made.

use std::f64::consts::TAU;
use std::path::{Path, PathBuf};

/// `sine-1` and `sine-2` are the halves of `sine(440.0, 3.0, 48_000)`: 72 000 frames each once the padding of the encoder is
/// gone. The AAC ones say how much that is in `iTunSMPB`. `hires.flac` is half a second of the same tone in 24 bit and 96 kHz.
pub const NAMES: &[&str] = &[
    "sine-1.flac",
    "sine-2.flac",
    "sine-1.mp3",
    "sine-2.mp3",
    "sine-1.opus",
    "sine-2.opus",
    "sine-1.ogg",
    "sine-2.ogg",
    "sine-1.m4a",
    "sine-2.m4a",
    "hires.flac",
];

/// One channel at half of full volume, beginning at zero.
pub fn sine(freq: f32, secs: f32, rate: u32) -> Vec<f32> {
    let step = TAU * f64::from(freq) / f64::from(rate);
    let frames = (f64::from(secs) * f64::from(rate)).round() as u32;
    (0..frames)
        .map(|frame| (0.5 * (f64::from(frame) * step).sin()) as f32)
        .collect()
}

/// A WAV file with 16 bits. With several channels their samples take turns.
pub fn wav(samples: &[f32], rate: u32, ch: u16) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let frame = ch * 2;
    let mut file = Vec::with_capacity(44 + size as usize);
    file.extend(b"RIFF");
    file.extend((36 + size).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend(1_u16.to_le_bytes()); // whole numbers, not packed
    file.extend(ch.to_le_bytes());
    file.extend(rate.to_le_bytes());
    file.extend((rate * u32::from(frame)).to_le_bytes());
    file.extend(frame.to_le_bytes());
    file.extend(16_u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    for sample in samples {
        let loud = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        file.extend(loud.to_le_bytes());
    }
    file
}

/// Where one of [`NAMES`] lies on this computer.
pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/audio").join(name)
}
