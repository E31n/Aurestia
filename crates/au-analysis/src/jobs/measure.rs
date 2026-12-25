//! One pass over the source. Only the similarity excerpt survives between blocks as PCM.

use au_audio::decode::{ByteSource, Decoded, Decoder};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::model::AudioFormat;
use au_contracts::rt::Runtime;
use au_store::media::TrackAnalysis;
use tokio::sync::watch;

use super::{ALGO_VERSION, Budget, Outcome};
use crate::beat::BeatAnalyzer;
#[cfg(not(target_family = "wasm"))]
use crate::features::features;
use crate::key::KeyAnalyzer;
use crate::loudness::Meter;

const RATE: u32 = 22_050;
const LIMIT: usize = RATE as usize * 600;
#[cfg(not(target_family = "wasm"))]
const EXCERPT: usize = RATE as usize * 30;

pub(super) fn empty(track: TrackId, analysed_at: UnixMs) -> TrackAnalysis {
    TrackAnalysis {
        track,
        algo_version: ALGO_VERSION,
        features: None,
        bpm: None,
        beat_grid: None,
        key: None,
        loudness_lufs: None,
        silence_head_ms: None,
        silence_tail_ms: None,
        analysed_at,
        peaks: None,
    }
}

pub(super) async fn song(
    track: TrackId,
    source: Box<dyn ByteSource>,
    hint: AudioFormat,
    rt: &dyn Runtime,
    budget: &watch::Receiver<Budget>,
    slot: usize,
) -> Result<Outcome, CoreError> {
    let mut began = rt.mono_ms();
    let mut decoder = Decoder::open(source, hint)?;
    let format = decoder.format();
    let rate = format.sample_rate_hz.unwrap_or(0);
    let channels = format.channels.unwrap_or(0);
    // Reject absurd header values before sizing the PCM block. These are
    // the rate limits of the loudness meter.
    if !(16..=2_822_400).contains(&rate) || !(1..=2).contains(&channels) {
        return Err(CoreError::new(ErrorCode::Unsupported, "invalid analysis format"));
    }
    let expected = decoder.frames().map_or(0, |n| {
        (n.saturating_mul(u64::from(RATE)) / u64::from(rate)).min(LIMIT as u64) as usize
    });
    let mut analysis = Measurements::new(rate, channels, expected);
    let block = (rate as usize).div_ceil(4) * usize::from(channels);
    let mut pcm = Vec::with_capacity(block);
    loop {
        if !budget.borrow().permits(slot) || budget.is_closed() {
            return Ok(Outcome::Interrupted);
        }
        pcm.clear();
        while pcm.len() < block {
            match decoder.next(&mut pcm)? {
                Decoded::End => break,
                Decoded::Frames(0) => return Err(CoreError::new(ErrorCode::Corrupt, "empty audio packet")),
                Decoded::Frames(_) => {}
            }
            if !budget.borrow().permits(slot) {
                return Ok(Outcome::Interrupted);
            }
        }
        if pcm.is_empty() {
            break;
        }
        for chunk in pcm.chunks(block) {
            if !budget.borrow().permits(slot) {
                return Ok(Outcome::Interrupted);
            }
            analysis.push(chunk);
        }

        // Batch sub-millisecond blocks to avoid paying a timer tick per block.
        // During playback repay the elapsed work with an equal rest.
        let elapsed = rt.mono_ms().saturating_sub(began);
        let paced = budget.borrow().threads <= 1;
        let quantum = if paced { 4 } else { 12 };
        if elapsed >= quantum {
            rt.sleep_ms(if paced { elapsed } else { 0 }).await;
            began = rt.mono_ms();
        }
        if pcm.len() < block {
            break;
        }
    }

    if !budget.borrow().permits(slot) {
        return Ok(Outcome::Interrupted);
    }
    let mut row = empty(track, rt.unix_ms());
    analysis.finish(&mut row);
    let elapsed = rt.mono_ms().saturating_sub(began);
    if budget.borrow().threads <= 1 && elapsed > 0 {
        rt.sleep_ms(elapsed).await;
    }
    if !budget.borrow().permits(slot) {
        return Ok(Outcome::Interrupted);
    }
    Ok(Outcome::Save(row))
}

struct Measurements {
    meter: Meter,
    waveform: Waveform,
    mono: Mono,
    beats: BeatAnalyzer,
    key: KeyAnalyzer,
    frames: u64,
    head: u64,
    tail: u64,
    #[cfg(not(target_family = "wasm"))]
    excerpt_start: usize,
    #[cfg(not(target_family = "wasm"))]
    excerpt: Vec<f32>,
}

impl Measurements {
    fn new(rate: u32, channels: u8, expected: usize) -> Self {
        Self {
            meter: Meter::new(rate, channels),
            waveform: Waveform::new(channels),
            mono: Mono::new(rate, channels),
            beats: BeatAnalyzer::new(RATE, expected),
            key: KeyAnalyzer::new(RATE),
            frames: 0,
            head: 0,
            tail: 0,
            #[cfg(not(target_family = "wasm"))]
            excerpt_start: expected.saturating_sub(EXCERPT) / 2,
            #[cfg(not(target_family = "wasm"))]
            excerpt: Vec::with_capacity(EXCERPT.min(expected)),
        }
    }

    fn push(&mut self, pcm: &[f32]) {
        self.meter.push(pcm);
        self.waveform.push(pcm);
        let channels = self.mono.channels;
        let frames = (pcm.len() / channels) as u64;
        // -60 dBFS on either channel. Opposite-phase stereo is still audible.
        let audible = |x: &f32| x.abs() > 0.001;
        if self.head == self.frames {
            self.head += pcm.iter().position(audible).map_or(frames, |i| (i / channels) as u64);
        }
        self.tail = pcm
            .iter()
            .rev()
            .position(audible)
            .map_or(self.tail + frames, |i| (i / channels) as u64);
        self.frames += frames;

        if self.mono.output == LIMIT {
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        let offset = self.excerpt_start.saturating_sub(self.mono.output);
        let samples = self.mono.push(pcm);
        self.beats.push(samples);
        self.key.push(samples);
        #[cfg(not(target_family = "wasm"))]
        if offset < samples.len() && self.excerpt.len() < EXCERPT {
            let count = (EXCERPT - self.excerpt.len()).min(samples.len() - offset);
            self.excerpt.extend_from_slice(&samples[offset..offset + count]);
        }
    }

    fn finish(self, row: &mut TrackAnalysis) {
        if self.frames == 0 {
            return;
        }
        let millis = |n: u64| (n.saturating_mul(1000) / u64::from(self.mono.rate)).min(u64::from(u32::MAX)) as u32;
        row.silence_head_ms = Some(millis(self.head));
        row.silence_tail_ms = Some(millis(self.tail));
        row.peaks = Some(self.waveform.finish());
        let level = self.meter.finish();
        row.loudness_lufs = level.lufs.is_finite().then_some(level.lufs);
        let (key, confidence) = self.key.finish();
        row.key = (confidence > 0.0).then_some(key);
        let grid = self.beats.finish();
        if grid.bpm > 0.0 {
            row.bpm = Some(grid.bpm);
            // Version 1: downbeat byte, confidence (LE f32), then LE u32 beat times in ms.
            let mut bytes = Vec::with_capacity(5 + 4 * grid.beats_ms.len());
            bytes.push(grid.downbeat);
            bytes.extend(grid.confidence.to_le_bytes());
            bytes.extend(grid.beats_ms.into_iter().flat_map(u32::to_le_bytes));
            row.beat_grid = Some(bytes);
        }
        #[cfg(not(target_family = "wasm"))]
        {
            // Bliss starts three descriptor threads of its own per song. Keep
            // them short-lived by analysing only a central 30-second excerpt.
            row.features = features(&self.excerpt).to_le_bytes();
        }
    }
}

const PARTS: usize = 400;
const MAX_BINS: usize = 32_768;

#[derive(Clone, Copy, Default)]
struct Bin {
    energy: f64,
    peak: f64,
}

/// Start at frame resolution. Merge adjacent bins when full to keep at most 512 KiB.
struct Waveform {
    bins: Vec<Bin>,
    width: usize,
    current: Bin,
    used: usize,
}

impl Waveform {
    fn new(channels: u8) -> Self {
        Self {
            bins: Vec::new(),
            width: usize::from(channels),
            current: Bin::default(),
            used: 0,
        }
    }

    fn push(&mut self, mut pcm: &[f32]) {
        while !pcm.is_empty() {
            let take = (self.width - self.used).min(pcm.len());
            for &sample in &pcm[..take] {
                let x = f64::from(sample);
                self.current.energy += x * x;
                self.current.peak = self.current.peak.max(x.abs());
            }
            pcm = &pcm[take..];
            self.used += take;
            if self.used == self.width {
                self.bins.push(std::mem::take(&mut self.current));
                self.used = 0;
                if self.bins.len() == MAX_BINS {
                    for i in 0..MAX_BINS / 2 {
                        let a = self.bins[2 * i];
                        let b = self.bins[2 * i + 1];
                        self.bins[i] = Bin {
                            energy: a.energy + b.energy,
                            peak: a.peak.max(b.peak),
                        };
                    }
                    self.bins.truncate(MAX_BINS / 2);
                    self.width *= 2;
                }
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        let width = self.width as u64;
        let total = self.bins.len() as u64 * width + self.used as u64;
        if self.used != 0 {
            self.bins.push(self.current);
        }
        // Count in fractions of a sample so even one frame fills all 400 parts.
        let mut levels = [0.0; PARTS];
        let mut loudest = 0.0_f64;
        for (i, level) in levels.iter_mut().enumerate() {
            let mut pos = i as u64 * total;
            let end = pos + total;
            let mut part = Bin::default();
            while pos < end {
                let index = pos / (width * PARTS as u64);
                let bin = self.bins[index as usize];
                let size = width.min(total - index * width);
                let next = end.min((index + 1) * width * PARTS as u64);
                part.energy += bin.energy * (next - pos) as f64 / size as f64;
                part.peak = part.peak.max(bin.peak);
                pos = next;
            }
            *level = 0.7 * (part.energy / total as f64).sqrt() + 0.3 * part.peak;
            loudest = loudest.max(*level);
        }
        if loudest == 0.0 {
            return vec![0; PARTS];
        }
        levels
            .into_iter()
            .map(|x| (255.0 * (x / loudest).sqrt()).round() as u8)
            .collect()
    }
}

/// Integrate each input frame over its overlap with the output sample.
/// Integer phase keeps the rate exact across packet boundaries (including 48 kHz).
struct Mono {
    rate: u32,
    channels: usize,
    remaining: u32,
    sum: f32,
    output: usize,
    block: Vec<f32>,
}

impl Mono {
    fn new(rate: u32, channels: u8) -> Self {
        Self {
            rate,
            channels: usize::from(channels),
            remaining: rate,
            sum: 0.0,
            output: 0,
            block: Vec::with_capacity((RATE as usize).div_ceil(4)),
        }
    }

    fn push(&mut self, pcm: &[f32]) -> &[f32] {
        self.block.clear();
        let scale = 1.0 / self.rate as f32;
        for frame in pcm.chunks_exact(self.channels) {
            let sample = if self.channels == 1 {
                frame[0]
            } else {
                (frame[0] + frame[1]) * 0.5
            };
            let mut width = RATE;
            while width > 0 {
                let take = self.remaining.min(width);
                self.sum += sample * take as f32;
                width -= take;
                self.remaining -= take;
                if self.remaining == 0 {
                    self.block.push(self.sum * scale);
                    self.sum = 0.0;
                    self.remaining = self.rate;
                    self.output += 1;
                    if self.output == LIMIT {
                        return &self.block;
                    }
                }
            }
        }
        &self.block
    }
}
