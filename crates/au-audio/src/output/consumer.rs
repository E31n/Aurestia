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
    /// From the ring to the ear.
    delay_frames: AtomicUsize,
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

    pub(crate) fn delay_frames(&self) -> usize {
        self.delay_frames.load(Ordering::Relaxed)
    }

    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    pub(crate) fn set_delay_frames(&self, frames: usize) {
        self.delay_frames.store(frames, Ordering::Relaxed);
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
    /// The end of what was dropped. It fades out while the new fades in.
    old: Vec<f32>,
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
            old: vec![0.0; fade_frames * channels],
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

        let (heard, read) = ring.places();
        let fade_frames = self.fade_frames.max(1);
        if read != heard {
            let left = read.wrapping_sub(heard);
            // A second jump may interrupt a blend. Keep the part of the first
            // tail that would still have played, in the same preallocated buffer.
            let progressed = fade_frames - self.fade_in_remaining;
            self.old.copy_within(progressed * channels.., 0);
            for (index, old) in self.old.iter_mut().enumerate() {
                let previous = self.fade_in_remaining.saturating_sub(index / channels);
                let weight = previous as f32 / fade_frames as f32;
                let sample = if index < left {
                    ring.sample(heard.wrapping_add(index))
                } else {
                    0.0
                };
                let clean = if sample.is_finite() { sample } else { 0.0 };
                *old = clean * (1.0 - weight) + *old * weight;
            }
            self.fade_in_remaining = fade_frames;
        }
        let available_frames = ring.available_from(read) / channels;
        let take = available_frames.min(frames);
        let underrun = take < frames;
        let fade_out_frames = take.clamp(1, fade_frames);
        let fade_start = take.saturating_sub(fade_out_frames);
        let mut fade_remaining = self.fade_in_remaining;

        for (frame_index, frame) in out.chunks_exact_mut(channels).enumerate() {
            if frame_index < take {
                let mut gain = 1.0f32;
                let mut old = None;
                if fade_remaining > 0 {
                    let progressed = fade_frames - fade_remaining;
                    gain = (progressed as f32 / fade_frames as f32).clamp(0.0, 1.0);
                    old = self.old.get(progressed * channels..);
                    fade_remaining -= 1;
                }
                let mut old_gain = 1.0 - gain;
                if underrun && frame_index >= fade_start {
                    let step = (frame_index - fade_start + 1) as f32 / fade_out_frames as f32;
                    let fade = (1.0 - step).clamp(0.0, 1.0);
                    gain *= fade;
                    old_gain *= fade;
                }
                let base = read.wrapping_add(frame_index * channels);
                for (channel, cell) in frame.iter_mut().enumerate() {
                    let raw = ring.sample(base.wrapping_add(channel));
                    let clean = if raw.is_finite() { raw } else { 0.0 };
                    let old = old.and_then(|old| old.get(channel)).map_or(0.0, |old| old * old_gain);
                    *cell = S::from_f32(clean * gain + old);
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
            self.old.fill(0.0);
        } else {
            self.fade_in_remaining = fade_remaining;
        }
        self.stats.record(frames, take);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_jump_continues_the_audible_blend() {
        let ring = Ring::new(48_000, 2);
        let mut device = DeviceConsumer::new(48_000, 2, Arc::default());
        ring.push(&[0.75; 480]);
        ring.begin_at(ring.end());
        ring.push(&[0.0; 720]);
        let mut first = [0.0_f32; 240];
        device.fill(&ring, &mut first);
        ring.begin_at(ring.end());
        ring.push(&[-0.5; 482]);
        let mut second = [0.0_f32; 482];
        device.fill(&ring, &mut second);
        assert!((first[239] - second[0]).abs() < 0.01);
        assert_eq!(&second[480..], &[-0.5; 2]);
    }

    #[test]
    fn underrun_fades_both_sides_of_a_jump() {
        let ring = Ring::new(48_000, 2);
        let mut device = DeviceConsumer::new(48_000, 2, Arc::default());
        ring.push(&[f32::NAN, 0.5, 0.5, 0.5]);
        ring.begin_at(ring.end());
        ring.push(&[0.5; 4]);
        let mut out = [0.0_f32; 6];
        device.fill(&ring, &mut out);
        assert_eq!(out, [0.0, 0.25, 0.0, 0.0, 0.0, 0.0]);
    }
}
