//! The overlap is measured in song frames. Its two independent streams meet in device frames.

use au_contracts::audio::{DspSettings, PlayItem, PlayToken};
use au_dsp::stretch::Stretcher;

use super::length::{Run, Stage};
use super::{Cursor, Input, Pipeline, frames};

#[derive(Clone, Copy)]
struct Join {
    from: PlayToken,
    seq: u32,
    to: PlayToken,
    first: u64,
    end: u64,
    next_start: u64,
    envelope_len: usize,
    envelope_at: usize,
}

impl Join {
    // Keep the envelope in step with the actual song cursor through quantised tempo,
    // live changes and the last rounded block. At constant speed the mixer just runs on.
    fn envelope(&mut self, run: Run) -> Option<(usize, usize)> {
        let elapsed = run.first.saturating_sub(self.first);
        let left = self.end.saturating_sub(run.first);
        let total = self.end - self.first;
        let expected = (elapsed as f64 * self.envelope_len as f64 / total as f64).round() as usize;
        let remaining = self.envelope_len.saturating_sub(self.envelope_at);
        let aligned = if left <= run.frames {
            remaining == run.len
        } else {
            remaining > run.len
        };
        if self.envelope_len != 0 && expected.abs_diff(self.envelope_at) <= 1 && aligned {
            return None;
        }
        let scale = (run.len as f64 / run.frames.max(1) as f64).clamp(0.49, 2.01);
        self.envelope_at = (elapsed as f64 * scale).round() as usize;
        let rest = if left <= run.frames {
            run.len
        } else {
            ((left as f64 * scale).round() as usize).max(run.len + 1)
        };
        self.envelope_len = self.envelope_at + rest;
        Some((self.envelope_len, self.envelope_at))
    }

    fn middle(self) -> u64 {
        self.first + (self.end - self.first).div_ceil(2)
    }
}

#[derive(Default)]
pub(super) struct Crossfade {
    pub(super) tail: Option<Input>,
    incoming: Vec<f32>,
    head: Option<Stage>,
    pub(super) swapped: bool,
    active: Option<Join>,
    resume: Option<Join>,
}

impl Crossfade {
    pub(super) fn configure(&mut self, settings: &DspSettings, samples: usize, rate: u32) {
        if settings.crossfade_ms > 0 {
            self.incoming.resize(samples, 0.0);
            self.head.get_or_insert_with(|| Stage::new(Box::<Stretcher>::default()));
        }
        if let Some(head) = &mut self.head {
            head.configure(settings, rate);
        }
    }

    pub(super) fn uses(&self, input: Option<&Input>) -> bool {
        self.active
            .is_some_and(|join| input.is_some_and(|i| i.track.token == join.from))
    }

    pub(super) fn reset(&mut self, cursor: Option<Cursor>, next: Option<&PlayItem>, same_device: bool) {
        // Pause rewinds both decoders to the listener. A seek has a new sequence, a skip has a new token.
        self.tail = None;
        self.swapped = false;
        if let Some(head) = &mut self.head {
            head.reset();
        }
        self.resume = self.active.take().or(self.resume).filter(|join| {
            same_device
                && next.is_some_and(|item| item.token == join.to)
                && cursor.is_some_and(|at| at.token == join.from && at.seq == join.seq && at.frame >= join.first)
        });
    }

    /// Reprepare the outgoing processor on the control task, outside render.
    pub(super) fn recycle(&mut self) {
        if std::mem::take(&mut self.swapped) {
            self.tail = None;
            if let Some(head) = &mut self.head {
                head.reset();
            }
        }
    }

    pub(super) fn audible_token(&self, run: Run) -> PlayToken {
        match self.active {
            Some(join) if join.from == run.track.token && run.first >= join.middle() => join.to,
            _ => run.track.token,
        }
    }

    /// The clock needs the incoming run's own source position, including what played before Advanced.
    pub(super) fn block(&mut self, run: Run) -> (Run, u64, &mut [f32]) {
        let Some(join) = self.active.as_mut().filter(|join| join.from == run.track.token) else {
            return (run, 0, &mut []);
        };
        let Some(head) = &mut self.head else {
            return (run, 0, &mut []);
        };
        let Some((pcm, mut next)) = head.front() else {
            return (run, 0, &mut []);
        };
        let input = &mut self.incoming[..run.len * 2];
        input.copy_from_slice(&pcm[..run.len * 2]);
        head.consume(run.len);
        join.envelope_at += run.len;
        if run.first < join.middle() {
            return (run, 0, input);
        }
        let lead = next.first.saturating_sub(join.next_start);
        (next.take(run.len), lead, input)
    }
}

impl Input {
    fn duration(&self, rate: u32) -> u64 {
        let end = if self.data.end { self.last } else { None };
        end.unwrap_or_else(|| frames(self.end_ms, rate))
            .saturating_sub(frames(self.start_ms, rate))
    }

    fn skip_head(&mut self, mut skip: usize) {
        while skip != 0 {
            let Some(packet) = self.data.packets.front() else { break };
            let left = packet.stereo.len() / 2 - self.read;
            let discard = skip.min(left);
            skip -= discard;
            self.consume(discard, left);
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
        if target == 0 || self.joined || self.crossfade.swapped {
            return limit;
        }
        let (Some(current), Some(next)) = (&self.current, &mut self.next) else {
            return limit;
        };
        // A loop never reports EOF. Only commit once the entire tail and head are in memory.
        if current.track.token != run.track.token || !current.data.end {
            return limit;
        }
        let Some(end) = current.last else { return limit };
        let available = next.data.frames.min(target) as u64;
        let first = end.saturating_sub(available);
        if run.first < first {
            return limit.min(run.until(first));
        }
        if end.saturating_sub(run.first) < 2 {
            return limit;
        }
        let Some(packet) = next.data.packets.front() else {
            return limit;
        };
        let resume = self
            .crossfade
            .resume
            .take()
            .filter(|join| join.to == next.track.token && join.first >= first && join.end == end);
        let first = resume.map_or(run.first, |join| join.first);
        let position = run.first.saturating_sub(first);
        let join = Join {
            from: run.track.token,
            seq: self.clock.cursor.map_or(0, |at| at.seq),
            to: next.track.token,
            first,
            end,
            next_start: packet.first + next.read as u64,
            envelope_len: 0,
            envelope_at: 0,
        };
        next.skip_head(position as usize);
        self.crossfade.active = Some(join);
        limit
    }

    pub(super) fn prepare_mix(&mut self, run: Run, limit: usize) -> usize {
        let mut n = limit;
        if self.crossfade.active.is_none_or(|join| join.from != run.track.token) {
            n = self.start_mix(run, limit);
        }
        let Some(join) = self
            .crossfade
            .active
            .as_mut()
            .filter(|join| join.from == run.track.token)
        else {
            return n;
        };
        if run.first < join.middle() {
            n = n.min(run.until(join.middle()));
        }
        // Promotion moves the incoming queue from next to current while the producer is still mixing.
        let input = self
            .current
            .iter_mut()
            .chain(&mut self.next)
            .find(|i| i.track.token == join.to);
        let (Some(input), Some(head)) = (input, &mut self.crossfade.head) else {
            return 0;
        };
        loop {
            if let Some((_, next)) = head.front() {
                if let Some((length, position)) = join.envelope(run) {
                    self.chain.begin_crossfade(next.track.gain, length, position);
                }
                return n.min(next.len);
            }
            if input.data.frames > 0 {
                if !input.pass(head) {
                    return 0;
                }
            } else if !input.data.end || head.finish() {
                if input.data.blocked {
                    self.clock.underrun(input.track.token, self.info.sample_rate_hz);
                }
                return 0;
            }
        }
    }

    /// Never feed the head through the outgoing delay line as well. This also covers an
    /// overlap shorter than the stretch lookahead, before its first sample has emerged.
    pub(super) fn separate_streams(&self, token: PlayToken) -> bool {
        !self.crossfade.swapped
            && (self.crossfade.active.is_some_and(|join| join.from == token)
                || (!self.joined && self.overlap_frames() > 0 && self.next.as_ref().is_some_and(|i| i.data.frames > 0)))
    }

    pub(super) fn hand_over(&mut self, token: PlayToken) {
        if let Some(head) = &mut self.crossfade.head {
            std::mem::swap(&mut self.stretch, head);
            self.crossfade.swapped = true;
        }
        self.gate.reset();
        self.joined = self.current.as_ref().is_some_and(|i| i.track.token == token);
    }
}
