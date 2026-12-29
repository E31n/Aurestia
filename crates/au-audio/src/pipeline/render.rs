//! Runs on the sink's producer task, ahead of the device. It can only consume packets already in memory.

use au_dsp::chain::Block;

use super::clock::Silence;
use super::length::{Run, Stage};
use super::{Input, Mode, Pipeline, frames};
use crate::output::{Ask, Place};

impl Input {
    pub(super) fn pass(&mut self, gate: &mut Stage) -> bool {
        let Some(packet) = self.data.packets.front() else {
            return false;
        };
        let samples = &packet.stereo[2 * self.read..];
        let left = samples.len() / 2;
        let run = Run {
            track: self.track,
            first: packet.first + self.read as u64,
            frames: left as u64,
            len: left,
        };
        let used = gate.process(samples, run);
        self.consume(used, left);
        used > 0 || gate.front().is_some()
    }

    pub(super) fn consume(&mut self, used: usize, left: usize) {
        self.data.frames -= used;
        if used == left {
            self.data.packets.pop_front();
            self.read = 0;
        } else {
            self.read += used;
        }
    }
}

impl Pipeline {
    /// Pull from the last stage first. A node may consume many packets without making any frames,
    /// or make more than one block from a single packet.
    pub(super) fn pump(&mut self) -> Result<(), Silence> {
        while self.stretch.front().is_none() {
            if let Some((samples, run)) = self.gate.front() {
                let used = self.stretch.process(samples, run);
                if used == 0 && self.stretch.front().is_none() {
                    return Err(Silence::Waiting);
                }
                self.gate.consume(used);
                continue;
            }
            let input = if self.joined { &mut self.next } else { &mut self.current };
            let input = self
                .crossfade
                .tail
                .as_mut()
                .filter(|_| !self.crossfade.swapped)
                .or(input.as_mut());
            let Some(input) = input else { return Err(Silence::Idle) };
            let token = input.track.token;
            if input.data.frames > 0 {
                let bypass = self.settings.skip_silence && (input.same_previous || input.track.same_album);
                if self.settings.skip_silence
                    && let Some(packet) = input.data.packets.front()
                    && !self.gate.prepare_gate(token, packet.first + input.read as u64, bypass)
                {
                    continue;
                }
                let stage = if bypass { &mut self.stretch } else { &mut self.gate };
                if !input.pass(stage) {
                    return Err(Silence::Waiting);
                }
            } else if !input.data.end {
                if input.data.blocked {
                    self.clock.underrun(token, self.info.sample_rate_hz);
                }
                return Err(Silence::Waiting);
            } else if self.separate_streams(token) {
                if self.gate.finish() && self.stretch.finish() {
                    self.hand_over(token);
                }
            } else if !self.joined && self.next.is_some() {
                self.joined = true;
            } else {
                self.draining = true;
                if self.gate.finish() && self.stretch.finish() {
                    return Err(Silence::End);
                }
            }
        }
        Ok(())
    }

    pub fn render(&mut self, ask: Ask<'_>, now: u64) -> Place {
        let Ask { samples, info, ahead } = ask;
        samples.fill(0.0);
        if info != self.info {
            // Rebuilding converters and repositioning both decoders belong to the control task.
            let first = self.changed.replace(info) != Some(info);
            return if first { Place::Now } else { Place::Next };
        }
        let jump = std::mem::take(&mut self.jump);
        if jump {
            self.farewell.settle(crate::short::queued().unwrap_or(ahead));
        }
        let (jump, ahead) = self.sounds.begin(jump, ahead);
        self.clock.anchor(now, ahead);
        if self.ambient_tail > 0 {
            // Finishing the fade in the producer still leaves unheard samples in the device queue.
            let left = ahead.saturating_add(self.ambient_tail) as u64;
            self.ambient_until = now.saturating_add(super::scale(left, 1_000, info.sample_rate_hz));
        }
        let channels = info.channels.max(1);
        let mut out = samples;
        while out.len() >= channels {
            let limit = (out.len() / channels).min(self.scratch.len() / 2);
            let replay = self.sounds.replay(&mut self.scratch[..limit * 2]);
            let result = match self.mode {
                _ if replay > 0 => Ok(()),
                Mode::Idle => Err(Silence::Idle),
                Mode::Fade => self.pump().map_err(|_| Silence::Idle),
                Mode::Play => self.pump(),
            };
            let n = match result {
                Ok(()) if replay > 0 => replay,
                Ok(()) => {
                    let Some(n) = self.music_block(limit) else { break };
                    n
                }
                Err(why) => {
                    if matches!(self.mode, Mode::Fade) {
                        self.mode = Mode::Idle;
                    }
                    self.silent_block(why, limit)
                }
            };
            if replay == 0 {
                self.ambient_tail = self.ambient_tail.saturating_sub(n);
            }
            let (block, rest) = out.split_at_mut(n * channels);
            for (frame, &[l, r]) in block
                .chunks_exact_mut(channels)
                .zip(self.scratch[..n * 2].as_chunks::<2>().0)
            {
                if channels == 1 {
                    frame[0] = (l + r) * 0.5;
                } else {
                    frame[0] = l;
                    frame[1] = r;
                }
            }
            out = rest;
        }
        if jump { Place::Now } else { Place::Next }
    }

    fn music_block(&mut self, limit: usize) -> Option<usize> {
        let (input, mut run) = self.stretch.front()?;
        // Pump first so true EOF can still end playback. Leave the first recovered run
        // queued until the wait expires, even if that happens partway through this block.
        let hold = self.clock.recovery_frames(self.crossfade.audible_token(run), limit);
        if hold > 0 {
            return Some(self.silent_block(Silence::Waiting, hold));
        }
        let mut n = run.len.min(limit);
        if matches!(self.mode, Mode::Fade) {
            n = n.min(self.fade_left);
        }
        self.scratch[..n * 2].copy_from_slice(&input[..n * 2]);
        n = self.prepare_mix(run, n);
        if n == 0 {
            // Incoming lookahead may still be waiting for a network packet.
            return Some(self.silent_block(Silence::Waiting, limit));
        }
        self.stretch.consume(n);
        self.mix(n, run.take(n));
        Some(n)
    }

    fn silent_block(&mut self, why: Silence, n: usize) -> usize {
        let samples = &mut self.scratch[..2 * n];
        let start = self.clock.given;
        self.clock.silence(why, n);
        if self.ambient.is_empty() && self.ambient_tail == 0 && !self.farewell.audible(start) {
            self.sounds.silence(samples);
            return n;
        }
        // The device and the layers keep running, but neither the song nor its clock advances.
        samples.fill(0.0);
        self.chain.process_with(
            Block {
                samples,
                channels: 2,
                sample_rate: self.info.sample_rate_hz,
            },
            |block| {
                self.farewell.add(start, block.samples);
                self.sounds.mix(block);
            },
        );
        n
    }

    fn mix(&mut self, n: usize, run: Run) {
        if self.track != Some(run.track) {
            self.track = Some(run.track);
            self.chain.set_track(run.track.gain, run.track.same_album);
        }
        let samples = &mut self.scratch[..2 * n];
        let sample_rate = self.info.sample_rate_hz;
        let fade = matches!(self.mode, Mode::Fade);
        let total = frames(30, sample_rate).max(1) as f32;
        let start = self.clock.given;
        let (audible, lead_in, incoming) = self.crossfade.block(run);
        self.history.remember(run.track.token, start, samples);
        self.farewell.fade_in(samples, incoming);
        // Fade both song inputs before adding ambience, including a pause during a crossfade.
        if fade {
            for input in [&mut *samples, &mut *incoming] {
                for (i, frame) in input.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                    let gain = (self.fade_left - i) as f32 / total;
                    frame[0] *= gain;
                    frame[1] *= gain;
                }
            }
            self.fade_left -= n;
        }
        self.chain.process_pair(
            Block {
                samples,
                channels: 2,
                sample_rate,
            },
            incoming,
            |block| {
                self.farewell.add(start, block.samples);
                // Keep the volume ramp and limiter history of the music independent of short sounds.
                // Even the release of a loud effect must not change what the visualiser sees.
                let dry = &mut self.dry[..2 * n];
                dry.copy_from_slice(block.samples);
                self.monitor.process(Block {
                    samples: dry,
                    channels: 2,
                    sample_rate,
                });
                self.tap.write(start, dry);
                self.sounds.mix(block);
            },
        );
        self.tap.meter(self.chain.levels());
        if fade && self.fade_left == 0 {
            self.mode = Mode::Idle;
        }
        self.clock.music(audible, lead_in);
    }
}
