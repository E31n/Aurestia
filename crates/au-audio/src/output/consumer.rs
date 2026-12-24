//! The device side of an output stream: ring reads, fades and counters.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::ring::Ring;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputStats {
    pub callbacks: u64,
    pub frames_requested: u64,
    pub frames_filled: u64,
    pub underruns: u64,
    pub underrun_frames: u64,
}

#[derive(Default)]
pub(crate) struct AtomicStats {
    callbacks: AtomicUsize,
    frames_requested: AtomicUsize,
    frames_filled: AtomicUsize,
    underruns: AtomicUsize,
    underrun_frames: AtomicUsize,
}

impl AtomicStats {
    pub(crate) fn snapshot(&self) -> OutputStats {
        OutputStats {
            callbacks: self.callbacks.load(Ordering::Relaxed) as u64,
            frames_requested: self.frames_requested.load(Ordering::Relaxed) as u64,
            frames_filled: self.frames_filled.load(Ordering::Relaxed) as u64,
            underruns: self.underruns.load(Ordering::Relaxed) as u64,
            underrun_frames: self.underrun_frames.load(Ordering::Relaxed) as u64,
        }
    }

    fn record(&self, requested: usize, filled: usize) {
        self.callbacks.fetch_add(1, Ordering::Relaxed);
        self.frames_requested.fetch_add(requested, Ordering::Relaxed);
        self.frames_filled.fetch_add(filled, Ordering::Relaxed);
        let missing = requested.saturating_sub(filled);
        if missing > 0 {
            self.underruns.fetch_add(1, Ordering::Relaxed);
            self.underrun_frames.fetch_add(missing, Ordering::Relaxed);
        }
    }
}

/// A sample type an output callback can write into.
pub(crate) trait SinkSample: Copy {
    fn from_f32(value: f32) -> Self;
}

impl SinkSample for f32 {
    fn from_f32(value: f32) -> Self {
        value
    }
}

pub(crate) struct DeviceConsumer {
    channels: usize,
    fade_frames: usize,
    fade_in_remaining: usize,
    stats: Arc<AtomicStats>,
}

impl DeviceConsumer {
    pub(crate) fn new(sample_rate_hz: u32, channels: usize, stats: Arc<AtomicStats>) -> Self {
        let channels = channels.max(1);
        let fade_frames = (sample_rate_hz as usize / 200).max(1);
        Self {
            channels,
            fade_frames,
            fade_in_remaining: 0,
            stats,
        }
    }

    /// Fills one device buffer. No allocation, locking, logging or panics.
    pub(crate) fn fill<S: SinkSample>(&mut self, ring: &Ring, out: &mut [S]) {
        let channels = self.channels.max(1);
        let frames = out.len() / channels;
        let zero = S::from_f32(0.0);
        if frames == 0 {
            for sample in out.iter_mut() {
                *sample = zero;
            }
            return;
        }

        let read = ring.read_index();
        let available_frames = ring.available_from(read) / channels;
        let take = available_frames.min(frames);
        let underrun = take < frames;
        let fade_frames = self.fade_frames.max(1);
        let fade_out_frames = take.clamp(1, fade_frames);
        let fade_start = take.saturating_sub(fade_out_frames);
        let mut fade_remaining = self.fade_in_remaining;

        for (frame_index, frame) in out.chunks_exact_mut(channels).enumerate() {
            if frame_index < take {
                let mut gain = 1.0f32;
                if fade_remaining > 0 {
                    let progressed = fade_frames - fade_remaining;
                    gain = (progressed as f32 / fade_frames as f32).clamp(0.0, 1.0);
                    fade_remaining -= 1;
                }
                if underrun && frame_index >= fade_start {
                    let step = (frame_index - fade_start + 1) as f32 / fade_out_frames as f32;
                    gain *= (1.0 - step).clamp(0.0, 1.0);
                }
                let base = read.wrapping_add(frame_index * channels);
                for (channel, cell) in frame.iter_mut().enumerate() {
                    let raw = ring.sample(base.wrapping_add(channel));
                    let clean = if raw.is_finite() { raw } else { 0.0 };
                    *cell = S::from_f32(clean * gain);
                }
            } else {
                for cell in frame.iter_mut() {
                    *cell = zero;
                }
            }
        }
        for sample in out.iter_mut().skip(frames * channels) {
            *sample = zero;
        }

        let consumed = take * channels;
        ring.commit_read(read.wrapping_add(consumed));
        if underrun {
            self.fade_in_remaining = fade_frames;
        } else {
            self.fade_in_remaining = fade_remaining;
        }
        self.stats.record(frames, take);
    }
}
