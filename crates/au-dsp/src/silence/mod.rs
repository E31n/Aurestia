//! Keep the two ends of a long pause, with a short fade on either side of the cut.

use std::collections::VecDeque;

use au_contracts::audio::DspSettings;

use crate::chain::{LengthNode, Moved};

const THRESHOLD: f32 = 0.001; // -60 dBFS

/// A frame or a whole interleaved packet is quiet only if every channel stays below -60 dBFS.
pub fn is_quiet(samples: &[f32]) -> bool {
    samples.iter().all(|x| x.abs() < THRESHOLD)
}

/// Lengths of the quiet edges of mono PCM, in whole milliseconds. An entirely silent
/// recording has only a head, so the two suggested trims never overlap.
pub fn find_silence(samples: &[f32], rate: u32) -> (u32, u32) {
    if rate == 0 {
        return (0, 0);
    }
    let head = samples.iter().take_while(|x| x.abs() < THRESHOLD).count();
    let tail = samples[head..].iter().rev().take_while(|x| x.abs() < THRESHOLD).count();
    let ms = |n: usize| ((n as u64).saturating_mul(1_000) / u64::from(rate)).min(u64::from(u32::MAX)) as u32;
    (ms(head), ms(tail))
}

#[derive(Debug)]
enum Phase {
    Listen,
    FadeOut(usize),
    Skip,
    Drain,
}

#[derive(Debug)]
pub struct SilenceGate {
    channels: usize,
    rate: u32,
    enabled: bool,
    prefix: usize,
    fade: usize,
    tail: usize,
    limit: usize,
    quiet_frames: usize,
    phase: Phase,
    pending: VecDeque<f32>,
}

impl SilenceGate {
    pub fn new() -> Self {
        Self {
            channels: 2,
            rate: 0,
            enabled: false,
            prefix: 0,
            fade: 0,
            tail: 0,
            limit: 0,
            quiet_frames: 0,
            phase: Phase::Listen,
            pending: VecDeque::new(),
        }
    }

    // Pass music and the first 230 ms of any pause without waiting for a decision.
    fn pass(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        let mut frames = input.len().min(output.len()) / self.channels;
        if self.enabled {
            for (i, frame) in input[..frames * self.channels].chunks_exact(self.channels).enumerate() {
                if !is_quiet(frame) {
                    self.quiet_frames = 0;
                } else if self.quiet_frames == self.prefix {
                    frames = i;
                    break;
                } else {
                    self.quiet_frames += 1;
                }
            }
        }
        let samples = frames * self.channels;
        output[..samples].copy_from_slice(&input[..samples]);
        Moved {
            used: frames,
            made: frames,
        }
    }

    fn fade_edge(&mut self, incoming: bool) {
        let scale = self.fade.saturating_sub(1).max(1) as f32;
        for (i, sample) in self.pending.iter_mut().take(self.fade * self.channels).enumerate() {
            let frame = i / self.channels;
            let gain = if incoming { frame } else { self.fade - 1 - frame };
            *sample *= gain as f32 / scale;
        }
    }

    fn emit(&mut self, output: &mut [f32], limit: usize) -> usize {
        let made = limit.min(self.delay_frames()).min(output.len() / self.channels);
        for (to, from) in output.iter_mut().zip(self.pending.drain(..made * self.channels)) {
            *to = from;
        }
        made
    }

    fn drain(&mut self, output: &mut [f32]) -> usize {
        if matches!(self.phase, Phase::Skip) {
            self.fade_edge(true);
        }
        self.phase = Phase::Drain;
        let made = self.emit(output, usize::MAX);
        if self.pending.is_empty() {
            self.reset();
        }
        made
    }

    // A skip releases only the oldest frames. Retaining the most recent quarter second
    // keeps the start of the next note and its position intact, even at EOF.
    fn skip(&mut self, input: &[f32]) -> Moved {
        let used = input
            .chunks_exact(self.channels)
            .take_while(|frame| is_quiet(frame))
            .count();
        let keep = self.tail.saturating_sub(used) * self.channels;
        self.pending.drain(..self.pending.len() - keep);
        self.pending
            .extend(&input[used.saturating_sub(self.tail) * self.channels..used * self.channels]);
        Moved { used, made: 0 }
    }
}

impl Default for SilenceGate {
    fn default() -> Self {
        Self::new()
    }
}

impl LengthNode for SilenceGate {
    fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize) {
        let channels = channels.max(1);
        if (self.rate, self.channels) != (sample_rate, channels) {
            self.reset();
            self.rate = sample_rate;
            self.channels = channels;
        }
        self.enabled = dsp.skip_silence && sample_rate >= 4;
        if !self.enabled {
            self.quiet_frames = 0;
            if self.pending.is_empty() {
                self.pending = VecDeque::new();
            }
            return;
        }

        let rate = sample_rate as usize;
        self.fade = rate.div_ceil(50);
        self.prefix = rate / 4 - self.fade;
        self.tail = rate / 2 - rate / 4;
        // The prefix already played counts towards the 1.5 s decision point.
        self.limit = rate.saturating_add(rate / 2) - self.prefix;
        // Only configuration may allocate. Bypass if this format cannot fit in memory.
        let capacity = self.limit.saturating_mul(channels);
        self.enabled = self.pending.try_reserve_exact(capacity - self.pending.len()).is_ok();
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        if output.len() < self.channels {
            return Moved::default();
        }
        if !self.enabled || matches!(self.phase, Phase::Drain) {
            if self.pending.is_empty() {
                return self.pass(input, output);
            }
            return Moved {
                used: 0,
                made: self.drain(output),
            };
        }
        if input.len() < self.channels {
            return Moved::default();
        }
        if matches!(self.phase, Phase::Listen) {
            if self.pending.is_empty() {
                let moved = self.pass(input, output);
                if moved.made > 0 {
                    return moved;
                }
            }
            let room = self.limit - self.delay_frames();
            let used = input
                .chunks_exact(self.channels)
                .take(room)
                .take_while(|frame| is_quiet(frame))
                .count();
            if used > 0 {
                self.pending.extend(&input[..used * self.channels]);
                return Moved { used, made: 0 };
            }
            // Peek at the first frame beyond 1.5 s. Leave it to the skip call so that
            // even a one-frame input ending here cannot mix a skip into finish().
            if is_quiet(&input[..self.channels]) {
                self.fade_edge(false);
                self.phase = Phase::FadeOut(self.fade);
            }
        }
        if let Phase::FadeOut(left) = self.phase {
            let made = self.emit(output, left);
            self.phase = if made == left {
                Phase::Skip
            } else {
                Phase::FadeOut(left - made)
            };
            return Moved { used: 0, made };
        }
        if matches!(self.phase, Phase::Skip) && is_quiet(&input[..self.channels]) {
            return self.skip(input);
        }
        Moved {
            used: 0,
            made: self.drain(output),
        }
    }

    fn finish(&mut self, output: &mut [f32]) -> usize {
        self.drain(output)
    }

    fn delay_frames(&self) -> usize {
        self.pending.len() / self.channels
    }

    fn reset(&mut self) {
        self.pending.clear();
        self.quiet_frames = 0;
        self.phase = Phase::Listen;
    }
}
