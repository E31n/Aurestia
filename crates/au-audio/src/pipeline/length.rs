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

    /// First device frame at or beyond a song-time boundary.
    pub fn until(self, frame: u64) -> usize {
        if frame <= self.first {
            return 0;
        }
        if frame >= self.first + self.frames {
            return self.len;
        }
        (u128::from(frame - self.first) * self.len as u128).div_ceil(u128::from(self.frames)) as usize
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
    last: Option<Run>,
}

impl Stage {
    pub fn new(node: Box<dyn LengthNode>) -> Self {
        Self {
            node,
            // At the minimum 1 ms loop, lookahead spans many discontinuous runs.
            pending: VecDeque::with_capacity(512),
            held: 0,
            ready: VecDeque::with_capacity(256),
            samples: vec![0.0; 4_096],
            read: 0,
            finished: false,
            last: None,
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
        self.last = None;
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
            let part = run.take(used);
            // Packet boundaries are irrelevant to the song clock. Coalescing here also keeps
            // prefill from fragmenting the queues when the decoder sends very short packets.
            if let Some(last) = self.pending.back_mut()
                && last.track == part.track
                && last.first + last.frames == part.first
            {
                last.len += part.len;
                last.frames += part.frames;
            } else {
                self.pending.push_back(part);
            }
            self.held += used;
        }
        let released = self.held.saturating_sub(self.node.delay_frames());
        self.release(released, moved.made.min(self.samples.len() / 2));
        used
    }

    /// A pause can only span contiguous frames of one song. Drain before a loop,
    /// track change or album bypass, leaving the downstream stretcher running.
    pub fn prepare_gate(&mut self, token: PlayToken, first: u64, bypass: bool) -> bool {
        if let Some(last) = self.pending.back().or(self.last.as_ref())
            && (bypass || last.track.token != token || last.first + last.frames != first)
        {
            if !self.finish() {
                return false;
            }
            self.reset();
        }
        true
    }

    /// Drain at the end of a stream.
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
        // A fractional speed can produce another output frame before the source cursor
        // advances a whole frame. Keep the PCM without counting the source interval twice.
        if count == 0
            && made != 0
            && let Some(at) = self.last.or_else(|| self.pending.front().copied())
        {
            self.ready.push_back(Run {
                len: made,
                frames: 0,
                ..at
            });
        }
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
            self.last = Some(Run {
                first: part.first + part.frames,
                frames: 0,
                len: 0,
                ..part
            });
            let mut end = (used as u64 * made as u64).div_ceil(count as u64) as usize;
            if used < count && made > written + 1 {
                end = end.min(made - 1);
            }
            if end > written {
                part.len = end - written;
                self.ready.push_back(part);
                written = end;
            }
        }
    }
}
