//! Metadata travels with the samples, including the samples held inside either length-changing node.

use std::collections::VecDeque;

use au_contracts::audio::{DspSettings, PlayToken};
use au_contracts::model::ReplayGain;
use au_dsp::chain::LengthNode;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Track {
    pub token: PlayToken,
    pub gain: ReplayGain,
    pub same_album: bool,
}

/// One straight piece of one song. Frame positions are in song time at the output sample rate.
/// `len` is the number of stereo frames occupied by this piece after processing.
#[derive(Clone, Copy)]
pub(super) struct Run {
    pub track: Track,
    pub first: u64,
    pub frames: u64,
    pub len: usize,
}

impl Run {
    pub fn offset(self, count: u64) -> u64 {
        (u128::from(self.frames) * u128::from(count) / self.len.max(1) as u128) as u64
    }

    pub fn take(&mut self, count: usize) -> Self {
        let frames = self.offset(count as u64);
        let part = Self {
            frames,
            len: count,
            ..*self
        };
        self.first += frames;
        self.frames -= frames;
        self.len -= count;
        part
    }
}

pub(super) struct Stage {
    node: Box<dyn LengthNode>,
    pending: VecDeque<Run>,
    held: usize,
    ready: VecDeque<Run>,
    samples: Vec<f32>,
    read: usize,
    finished: bool,
}

impl Stage {
    pub fn new(node: Box<dyn LengthNode>) -> Self {
        Self {
            node,
            pending: VecDeque::with_capacity(32),
            held: 0,
            ready: VecDeque::with_capacity(32),
            samples: vec![0.0; 4_096],
            read: 0,
            finished: false,
        }
    }

    pub fn configure(&mut self, dsp: &DspSettings, rate: u32) {
        self.node.configure(dsp, rate, 2);
    }

    pub fn reset(&mut self) {
        self.node.reset();
        self.held = 0;
        self.pending.clear();
        self.ready.clear();
        self.read = 0;
        self.finished = false;
    }

    pub fn front(&self) -> Option<(&[f32], Run)> {
        let run = *self.ready.front()?;
        Some((&self.samples[self.read..self.read + run.len * 2], run))
    }

    pub fn consume(&mut self, frames: usize) {
        if let Some(run) = self.ready.front_mut() {
            run.take(frames);
            self.read += 2 * frames;
            if run.len == 0 {
                self.ready.pop_front();
            }
        }
    }

    pub fn process(&mut self, input: &[f32], mut run: Run) -> usize {
        let moved = self.node.process(input, &mut self.samples);
        let used = moved.used.min(run.len);
        if used > 0 {
            self.pending.push_back(run.take(used));
            self.held += used;
        }
        let released = self.held.saturating_sub(self.node.delay_frames());
        self.release(released, moved.made.min(self.samples.len() / 2));
        used
    }

    /// Called repeatedly at the final end only. Across a join both nodes keep their delay lines.
    pub fn finish(&mut self) -> bool {
        if !self.finished {
            let made = self.node.finish(&mut self.samples).min(self.samples.len() / 2);
            self.finished = made == 0;
            let released = self.held.saturating_sub(self.node.delay_frames());
            self.release(released, made);
        }
        self.finished
    }

    fn release(&mut self, count: usize, made: usize) {
        self.read = 0;
        let mut used = 0;
        let mut written = 0;
        while used < count {
            let Some(run) = self.pending.front_mut() else { break };
            let take = run.len.min(count - used);
            let mut part = run.take(take);
            if run.len == 0 {
                self.pending.pop_front();
            }
            self.held -= take;
            used += take;
            // Split on song and loop boundaries even when the node returns a delayed block.
            // No output means this part was skipped. It advances the song without adding heard time.
            let end = used * made / count;
            if end > written {
                part.len = end - written;
                self.ready.push_back(part);
                written = end;
            }
        }
    }
}
