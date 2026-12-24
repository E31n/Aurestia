//! The producer side of an output stream.

use std::sync::Arc;

use super::StreamInfo;
use super::ring::Ring;

pub(crate) struct Producer {
    render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>,
    info: StreamInfo,
    ring: Arc<Ring>,
    scratch: Vec<f32>,
    max_frames: usize,
}

impl Producer {
    pub(crate) fn new(
        render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>,
        info: StreamInfo,
        ring: Arc<Ring>,
    ) -> Self {
        let channels = info.channels.max(1);
        let max_frames = (info.sample_rate_hz as usize / 100).max(1);
        Self {
            render,
            info,
            ring,
            scratch: vec![0.0; max_frames * channels],
            max_frames,
        }
    }

    pub(crate) fn prefill(&mut self, target_samples: usize) {
        let mut turns = 0usize;
        while self.ring.available_samples() < target_samples && turns < 1024 {
            if self.fill_once() == 0 {
                break;
            }
            turns += 1;
        }
    }

    /// Renders one chunk into the ring and returns the number of samples stored.
    pub(crate) fn fill_once(&mut self) -> usize {
        let channels = self.info.channels.max(1);
        let free_frames = self.ring.free_samples() / channels;
        if free_frames == 0 {
            return 0;
        }
        let frames = free_frames.min(self.max_frames);
        let samples = frames * channels;
        let info = self.info;
        let Self {
            render,
            scratch,
            ring,
            ..
        } = self;
        let Some(slice) = scratch.get_mut(..samples) else {
            return 0;
        };
        slice.fill(0.0);
        render(&mut *slice, info);
        ring.push(slice)
    }

    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    pub(crate) fn reconfigure(&mut self, ring: Arc<Ring>, info: StreamInfo) {
        let channels = info.channels.max(1);
        self.max_frames = (info.sample_rate_hz as usize / 100).max(1);
        self.scratch.clear();
        self.scratch.resize(self.max_frames * channels, 0.0);
        self.ring = ring;
        self.info = info;
    }
}
