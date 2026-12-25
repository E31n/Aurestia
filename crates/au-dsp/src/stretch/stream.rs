//! Sequential version of the SPK-04 adapter. Seeking and looping happen upstream of LengthNode.

use timestretch::{
    AppliedParameters, Backend, Parameters, PitchRatio, PreparedSession, ProcessStatus, RatioConstraint, SessionConfig,
    SourceAccess, StreamSession, TempoRate,
};

use crate::chain::Moved;

pub(super) fn parameters(speed: f32, semitones: f32) -> Parameters {
    Parameters {
        tempo: TempoRate::new(f64::from(speed.clamp(0.5, 2.0))).unwrap_or_default(),
        pitch: PitchRatio::from_semitones(f64::from(semitones.clamp(-12.0, 12.0))).unwrap_or_default(),
        constraint: RatioConstraint::PreserveDuration,
    }
}

pub(super) struct Stream {
    session: StreamSession,
    channels: usize,
    next_id: u64,
    requested: Option<Parameters>,
    // Duration is piecewise linear between *applied* changes. Retain the last breakpoint so
    // a return to bypass can align a dry tail exactly with the end of the flushed output.
    anchor: f64,
    applied: AppliedParameters,
    dry: Vec<f32>,
    intro: Vec<f32>,
    retiring: bool,
}

impl Stream {
    pub fn new(rate: u32, channels: usize, params: Parameters, fade_in: bool) -> Option<Self> {
        let config = SessionConfig {
            source_sample_rate: rate,
            output_sample_rate: rate,
            channels,
            backend: Backend::Portable,
            source_access: SourceAccess::Sequential,
            parameters: params,
            ..Default::default()
        };
        let session = PreparedSession::new(config).ok()?.activate();
        let applied = session.applied_parameters();
        let mut stream = Self {
            session,
            channels,
            next_id: 1,
            requested: None,
            anchor: 0.0,
            applied,
            dry: vec![0.0; (rate as usize).div_ceil(50) * channels],
            intro: if fade_in {
                vec![0.0; (rate as usize).div_ceil(50) * channels]
            } else {
                Vec::new()
            },
            retiring: false,
        };
        stream.correct_pitch();
        Some(stream)
    }

    pub fn change(&mut self, params: Parameters) {
        // Coalesce updates while the host is still consuming the previous quantum.
        self.requested = Some(params);
    }

    fn ramp(&mut self, params: Parameters) {
        let at = self.session.commit_horizon();
        let old = self.applied.requested;
        let ramp = self.dry.len() / self.channels;
        // Commands apply at analysis boundaries. Interpolate tempo and log pitch over 20 ms.
        for step in 1..=4 {
            let t = f64::from(step) / 4.0;
            let speed = old.tempo.get() * (1.0 - t) + params.tempo.get() * t;
            let pitch = old.pitch.get().powf(1.0 - t) * params.pitch.get().powf(t);
            let next = Parameters {
                tempo: TempoRate::new(speed).unwrap_or(params.tempo),
                pitch: PitchRatio::new(pitch).unwrap_or(params.pitch),
                ..params
            };
            self.schedule(at + (ramp * (step - 1) as usize / 4) as u64, next);
        }
    }

    fn schedule(&mut self, at: u64, params: Parameters) {
        if self.session.schedule(self.next_id, at, params).is_ok() {
            self.next_id = self.next_id.wrapping_add(1);
        }
    }

    fn correct_pitch(&mut self) {
        let mut params = self.applied.requested;
        let error = 1200.0 * (self.applied.achieved_pitch / params.pitch.get()).log2();
        if params.constraint == RatioConstraint::PreserveDuration && error.abs() > 3.0 {
            // Native hop quantisation cannot always satisfy both constraints. The session's
            // position then follows the achieved tempo, including at extreme combined ratios.
            params.constraint = RatioConstraint::PreservePitch;
            self.schedule(self.session.commit_horizon(), params);
        }
    }

    pub fn delay(&self) -> usize {
        let supplied = self.session.counters().supplied_frames;
        supplied.saturating_sub(self.session.position().round() as u64) as usize
    }

    pub fn retire(&mut self) {
        self.retiring = true;
        let count = self.session.counters().supplied_frames;
        let offset = (count % (self.dry.len() / self.channels) as u64) as usize;
        self.dry.rotate_left(offset * self.channels);
        let _ = self.session.finish_input();
    }

    pub fn finish(&mut self, output: &mut [f32]) -> usize {
        let _ = self.session.finish_input();
        self.process(&[], output).made
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        let channels = self.channels;
        let mut moved = Moved::default();
        let capacity = output.len() / channels;
        while moved.made < capacity {
            if self.session.output_ready() != 0 {
                let samples = &mut output[moved.made * channels..capacity * channels];
                let Ok(stamp) = self.session.read_output(samples) else {
                    break;
                };
                if stamp.frames == 0 {
                    break;
                }
                self.blend(stamp.start_frame, &mut samples[..stamp.frames * channels]);
                // The next stage takes ownership of these frames and their song-time span now.
                // Only au-audio's Clock advances the listener, after the device queue drains.
                let Ok(receipt) = stamp.consumed(stamp.frames) else {
                    break;
                };
                if self.session.acknowledge(receipt).is_err() {
                    break;
                }
                moved.made += stamp.frames;
                continue;
            }
            if let Some(params) = self.requested.take() {
                self.ramp(params);
            }
            let report = self.session.advance(64);
            while let Some(change) = self.session.next_applied() {
                self.anchor += (change.applied_at - self.applied.applied_at) as f64 / self.applied.achieved_stretch;
                self.applied = change;
                if change.command_id.wrapping_add(1) == self.next_id {
                    self.correct_pitch();
                }
            }
            if report.output_ready > 0 {
                continue;
            }
            match report.status {
                ProcessStatus::NeedSource => {
                    let Some(request) = self.session.source_request() else {
                        break;
                    };
                    let n = request.frames.min(2048).min(input.len() / channels - moved.used);
                    if n == 0 {
                        break;
                    }
                    let samples = &input[moved.used * channels..(moved.used + n) * channels];
                    if self.session.supply(request, samples).is_err() {
                        break;
                    }
                    self.remember(request.start_frame, samples);
                    moved.used += n;
                }
                ProcessStatus::Progress | ProcessStatus::Priming => continue,
                _ => break,
            }
        }
        moved
    }

    fn remember(&mut self, first: u64, mut samples: &[f32]) {
        let frames = self.dry.len() / self.channels;
        // Keep the start intact until it has been heard, even if prefill exceeds the ramp.
        if !self.intro.is_empty() && first < frames as u64 {
            let dst = &mut self.intro[first as usize * self.channels..];
            let n = samples.len().min(dst.len());
            dst[..n].copy_from_slice(&samples[..n]);
        }
        let mut start = (first % frames as u64) as usize * self.channels;
        while !samples.is_empty() {
            let n = samples.len().min(self.dry.len() - start);
            self.dry[start..start + n].copy_from_slice(&samples[..n]);
            samples = &samples[n..];
            start = 0;
        }
    }

    fn blend(&mut self, start: u64, samples: &mut [f32]) {
        if self.intro.is_empty() && !self.retiring {
            return;
        }
        let ramp = (self.dry.len() / self.channels) as u64;
        let left = (self.session.counters().supplied_frames as f64 - self.anchor).max(0.0);
        let end = self.applied.applied_at + (left * self.applied.achieved_stretch).round() as u64;
        for (i, frame) in samples.chunks_exact_mut(self.channels).enumerate() {
            let at = start + i as u64;
            let (index, wet) = if self.retiring {
                let remaining = end.saturating_sub(at);
                if remaining > ramp || remaining == 0 {
                    continue;
                }
                (ramp - remaining, (remaining - 1) as f32 / ramp as f32)
            } else if at < ramp {
                (at, at as f32 / ramp as f32)
            } else {
                self.intro.clear();
                break;
            };
            let offset = index as usize * self.channels;
            let data = if self.retiring { &self.dry } else { &self.intro };
            for (sample, dry) in frame.iter_mut().zip(&data[offset..]) {
                *sample = *dry + wet * (*sample - *dry);
            }
        }
    }
}
