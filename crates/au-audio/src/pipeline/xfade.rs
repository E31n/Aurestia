//! The packet queues hold both sides of the overlap. Only one block of incoming PCM needs copying.

use au_contracts::audio::{DspSettings, PlayItem, PlayToken};

use super::length::{Run, Track};
use super::{Cursor, Input, Pipeline, frames};

#[derive(Clone, Copy)]
struct Join {
    from: PlayToken,
    seq: u32,
    to: Track,
    first: u64,
    next_start: u64,
    length: usize,
    position: usize,
}

#[derive(Default)]
pub(super) struct Crossfade {
    pub(super) tail: Option<Input>,
    incoming: Vec<f32>,
    active: Option<Join>,
    resume: Option<Join>,
}

impl Crossfade {
    pub(super) fn configure(&mut self, settings: &DspSettings, samples: usize) {
        if settings.crossfade_ms > 0 {
            self.incoming.resize(samples, 0.0);
        }
    }

    pub(super) fn uses(&self, input: Option<&Input>) -> bool {
        self.active
            .is_some_and(|join| input.is_some_and(|i| i.track.token == join.from))
    }

    pub(super) fn reset(&mut self, cursor: Option<Cursor>, next: Option<&PlayItem>, same_device: bool) {
        // Pause rewinds both decoders to the listener. A seek has a new sequence, a skip has a new token.
        self.tail = None;
        self.resume = self.active.take().or(self.resume).filter(|join| {
            same_device
                && next.is_some_and(|item| item.token == join.to.token)
                && cursor.is_some_and(|at| at.token == join.from && at.seq == join.seq && at.frame >= join.first)
        });
    }

    /// Split runs at the midpoint so the existing device clock, including its output delay, owns Advanced.
    pub(super) fn block(&mut self, run: Run) -> (Run, u64, &mut [f32]) {
        let Some(join) = &mut self.active else {
            return (run, 0, &mut []);
        };
        if run.track.token != join.from || join.position >= join.length {
            return (run, 0, &mut []);
        }
        let offset = join.position;
        join.position += run.len;
        let input = &mut self.incoming[..run.len * 2];
        if offset < join.length.div_ceil(2) {
            return (run, 0, input);
        }
        let audible = Run {
            track: join.to,
            first: join.next_start + offset as u64,
            ..run
        };
        (audible, offset as u64, input)
    }
}

impl Input {
    fn duration(&self, rate: u32) -> u64 {
        let end = if self.data.end { self.last } else { None };
        end.unwrap_or_else(|| frames(self.end_ms, rate))
            .saturating_sub(frames(self.start_ms, rate))
    }

    /// Skip any prefix heard before pausing, then copy the next complete block across packet boundaries.
    fn read_head(&mut self, mut skip: usize, mut out: &mut [f32]) {
        while !out.is_empty() {
            let Some(packet) = self.data.packets.front() else { break };
            let samples = &packet.stereo[2 * self.read..];
            let left = samples.len() / 2;
            let discard = skip.min(left);
            skip -= discard;
            let take = (out.len() / 2).min(left - discard);
            out[..2 * take].copy_from_slice(&samples[2 * discard..2 * (discard + take)]);
            out = &mut out[2 * take..];
            self.consume(discard + take, left);
        }
    }
}

impl Pipeline {
    pub(super) fn overlap_frames(&self) -> usize {
        let (Some(current), Some(next)) = (&self.current, &self.next) else {
            return 0;
        };
        if self.settings.crossfade_ms == 0 || next.track.same_album || next.planned_mix {
            return 0;
        }
        let rate = self.info.sample_rate_hz;
        let limit = current.duration(rate).min(next.duration(rate)) / 3;
        frames(self.settings.crossfade_ms.min(12_000), rate).min(limit) as usize
    }

    fn start_mix(&mut self, run: Run, limit: usize) -> usize {
        let target = self.overlap_frames();
        if target == 0 || self.joined {
            return limit;
        }
        let (Some(current), Some(next)) = (&self.current, &self.next) else {
            return limit;
        };
        // A loop never reports EOF. Only commit once the entire tail and head are in memory.
        if current.track.token != run.track.token || !current.data.end {
            return limit;
        }
        let Some(end) = current.last else { return limit };
        let left = end.saturating_sub(run.first) as usize;
        let available = next.data.frames.min(target);
        if left > available {
            return limit.min(left - available);
        }
        if left < 2 {
            return limit;
        }
        let Some(packet) = next.data.packets.front() else {
            return limit;
        };
        let resume = self.crossfade.resume.take().filter(|join| {
            join.to.token == next.track.token && join.length <= available && join.first + join.length as u64 == end
        });
        let length = resume.map_or(left, |join| join.length);
        let position = length.saturating_sub(left);
        self.chain.begin_crossfade(next.track.gain, length, position);
        self.crossfade.active = Some(Join {
            from: run.track.token,
            seq: self.clock.cursor.map_or(0, |at| at.seq),
            to: next.track,
            first: end - length as u64,
            next_start: packet.first + next.read as u64,
            length,
            position,
        });
        limit
    }

    pub(super) fn prepare_mix(&mut self, run: Run, limit: usize) -> usize {
        let mut skip = 0;
        let mut n = limit;
        if self.crossfade.active.is_none_or(|join| join.from != run.track.token) {
            n = self.start_mix(run, limit);
            skip = self.crossfade.active.map_or(0, |join| join.position);
        }
        let Some(join) = self.crossfade.active else { return n };
        if join.from != run.track.token || join.position >= join.length {
            return n;
        }
        let mid = join.length.div_ceil(2);
        let boundary = if join.position < mid { mid } else { join.length };
        n = n.min(boundary - join.position);
        // Promotion moves the incoming queue from next to current while the producer is still mixing.
        if let Some(input) = self
            .current
            .iter_mut()
            .chain(&mut self.next)
            .find(|i| i.track.token == join.to.token)
        {
            input.read_head(skip, &mut self.crossfade.incoming[..2 * n]);
        }
        n
    }
}
