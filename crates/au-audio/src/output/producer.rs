//! The producer side of an output stream.

use std::sync::Arc;

use super::consumer::AtomicStats;
use super::ring::Ring;
use super::{Ask, Place, Render, StreamInfo};

pub(crate) struct Producer {
    render: Render,
    info: StreamInfo,
    ring: Arc<Ring>,
    stats: Arc<AtomicStats>,
    scratch: Vec<f32>,
    max_frames: usize,
}

impl Producer {
    pub(crate) fn new(render: Render, info: StreamInfo, ring: Arc<Ring>, stats: Arc<AtomicStats>) -> Self {
        let max_frames = (info.sample_rate_hz as usize / 100).max(1);
        Self {
            render,
            info,
            ring,
            stats,
            scratch: vec![0.0; max_frames * info.channels.max(1)],
            max_frames,
        }
    }

    pub(crate) fn info(&self) -> StreamInfo {
        self.info
    }

    /// Fills three quarters before the device begins to read.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    pub(crate) fn prefill(&mut self) {
        while self.ring.waiting_samples() < self.ring.capacity_samples() / 4 * 3 {
            if self.fill_once() == 0 {
                break;
            }
        }
    }

    /// Renders one block, 10 ms at most, and returns the number of samples it wrote.
    pub(crate) fn fill_once(&mut self) -> usize {
        let frames = self.frames(self.ring.free_samples());
        if frames == 0 {
            return 0;
        }
        match self.block(frames, self.ring.waiting_samples()) {
            Place::Next => self.push(frames),
            Place::Now => self.jump(frames),
        }
    }

    /// The block in `scratch` is the first of something new. The old ends only when enough of the new is there,
    /// otherwise the device would run dry right after the jump.
    fn jump(&mut self, frames: usize) -> usize {
        let mut from = self.ring.end();
        let mut written = self.push(frames);
        loop {
            let new = self.ring.end().wrapping_sub(from);
            let frames = self.frames(self.ring.room_samples());
            if frames == 0 || new >= self.ring.capacity_samples() / 2 {
                break;
            }
            if self.block(frames, new) == Place::Now {
                from = self.ring.end();
            }
            written += self.push(frames);
        }
        self.ring.begin_at(from);
        written
    }

    fn frames(&self, samples: usize) -> usize {
        (samples / self.info.channels.max(1)).min(self.max_frames)
    }

    fn block(&mut self, frames: usize, waiting: usize) -> Place {
        let channels = self.info.channels.max(1);
        let samples = self.scratch.get_mut(..frames * channels).unwrap_or_default();
        samples.fill(0.0);
        let ask = Ask {
            samples,
            info: self.info,
            ahead: waiting / channels + self.stats.delay_frames(),
        };
        crate::short::render_queued(&mut self.render, waiting / channels, ask)
    }

    fn push(&mut self, frames: usize) -> usize {
        let samples = self
            .scratch
            .get(..frames * self.info.channels.max(1))
            .unwrap_or_default();
        self.ring.push(samples)
    }

    /// Goes on with another device. What nobody heard yet moves along when the format is the same.
    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    pub(crate) fn reconfigure(&mut self, ring: Arc<Ring>, info: StreamInfo) {
        if info == self.info {
            let (_, read) = self.ring.places();
            let waiting: Vec<f32> = (0..self.ring.available_from(read))
                .map(|index| self.ring.sample(read.wrapping_add(index)))
                .collect();
            ring.push(&waiting);
        }
        self.max_frames = (info.sample_rate_hz as usize / 100).max(1);
        self.scratch.clear();
        self.scratch.resize(self.max_frames * info.channels.max(1), 0.0);
        self.ring = ring;
        self.info = info;
    }
}
