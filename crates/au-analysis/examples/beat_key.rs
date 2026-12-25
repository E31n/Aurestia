//! Pass one mono or stereo 16-bit PCM WAV path to inspect its tempo and key.

use std::io::{self, Write};
use std::{env, fs};

use au_analysis::beat::BeatAnalyzer;
use au_analysis::key::KeyAnalyzer;

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn wav(bytes: &[u8]) -> io::Result<(u32, usize, &[u8])> {
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WAVE") {
        return Err(invalid("expected a RIFF/WAVE file"));
    }
    let mut chunks = &bytes[12..];
    let mut format = None;
    let mut data = None;
    while let Some((header, rest)) = chunks.split_first_chunk::<8>() {
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let chunk = rest.get(..len).ok_or_else(|| invalid("truncated WAV chunk"))?;
        match &header[..4] {
            b"fmt " => format = Some(chunk),
            b"data" => data = Some(chunk),
            _ => {}
        }
        if format.is_some() && data.is_some() {
            break;
        }
        chunks = rest
            .get(len + len % 2..)
            .ok_or_else(|| invalid("missing WAV padding"))?;
    }
    let fmt = format
        .filter(|f| f.len() >= 16)
        .ok_or_else(|| invalid("missing WAV format"))?;
    let data = data.ok_or_else(|| invalid("missing WAV data"))?;
    let channels = usize::from(u16::from_le_bytes([fmt[2], fmt[3]]));
    let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
    if fmt[..2] != [1, 0] || fmt[14..16] != [16, 0] || !(1..=2).contains(&channels) {
        return Err(invalid("expected mono or stereo 16-bit PCM"));
    }
    if !(8000..=192000).contains(&rate) || !data.len().is_multiple_of(channels * 2) {
        return Err(invalid("unsupported rate or incomplete sample"));
    }
    Ok((rate, channels, data))
}

fn main() -> io::Result<()> {
    let path = env::args_os().nth(1).ok_or_else(|| invalid("pass a WAV file path"))?;
    let bytes = fs::read(path)?;
    let (rate, channels, data) = wav(&bytes)?;
    let width = channels * 2;
    let mut beat = BeatAnalyzer::new(rate, data.len() / width);
    let mut pitch = KeyAnalyzer::new(rate);
    let mut pcm = [0.0; 4096];
    for block in data.chunks(pcm.len() * width) {
        let mono = &mut pcm[..block.len() / width];
        for (sample, frame) in mono.iter_mut().zip(block.chunks(width)) {
            *sample = frame
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&pair| f32::from(i16::from_le_bytes(pair)))
                .sum::<f32>()
                / (32768.0 * channels as f32);
        }
        beat.push(mono);
        pitch.push(mono);
    }

    let grid = beat.finish();
    let (key, margin) = pitch.finish();
    let names = ["C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B"];
    let root = names[usize::from(key.pitch_class)];
    let mode = if key.minor { "minor" } else { "major" };
    let mut out = io::stdout().lock();
    writeln!(out, "{:.2} BPM (confidence {:.3})", grid.bpm, grid.confidence)?;
    writeln!(out, "{root} {mode} / {} (confidence {margin:.3})", key.camelot())?;
    writeln!(out, "Downbeat phase {}", grid.downbeat)?;
    writeln!(
        out,
        "First beats (ms) {:?}",
        &grid.beats_ms[..grid.beats_ms.len().min(16)]
    )
}
