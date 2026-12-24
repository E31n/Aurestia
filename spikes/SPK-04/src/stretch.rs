use crate::util::{Result, fail, max_adjacent_step, median_duration};
use std::time::Instant;
use timestretch::{
    AppliedParameters, Backend, Epoch, OutputConsumption, OutputStamp, Parameters, PitchRatio, PreparedSession,
    ProcessStatus, RatioConstraint, SessionConfig, SourceAccess, StreamSession, TempoRate, TimingInfo,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct Moved {
    pub used: usize,
    pub made: usize,
    pub stamp: Option<OutputStamp>,
}

pub struct StretchSummary {
    pub input_frames: usize,
    pub output_frames: usize,
    pub achieved_stretch: f64,
    pub achieved_pitch: f64,
}

fn timestretch_parameters(speed: f32, pitch_semitones: f32) -> Result<Parameters> {
    let tempo = TempoRate::new(speed as f64)?;
    let pitch = PitchRatio::from_semitones(pitch_semitones as f64)?;
    let parameters = Parameters {
        tempo,
        pitch,
        constraint: RatioConstraint::PreservePitch,
    };
    parameters.validate()?;
    Ok(parameters)
}

pub fn render_timestretch(
    input: &[f32],
    speed: f32,
    pitch_semitones: f32,
    rate: u32,
    channels: usize,
) -> Result<(Vec<f32>, StretchSummary)> {
    let config = SessionConfig {
        source_sample_rate: rate,
        output_sample_rate: rate,
        channels,
        backend: Backend::Portable,
        parameters: timestretch_parameters(speed, pitch_semitones)?,
        ..Default::default()
    };
    let rendered = timestretch::render(input, config)?;
    let summary = StretchSummary {
        input_frames: input.len() / channels,
        output_frames: rendered.report.output_frames as usize,
        achieved_stretch: rendered.report.parameters.achieved_stretch,
        achieved_pitch: rendered.report.parameters.achieved_pitch,
    };
    Ok((rendered.samples, summary))
}

pub struct ConstraintMetrics {
    pub position_seconds: f64,
    pub position_error_ms: f64,
    pub pitch_cents: f64,
    pub achieved_stretch: f64,
    pub achieved_pitch: f64,
    pub output_frames: usize,
}

/// Measure the two DSP-04 criteria that `RatioConstraint` trades off:
/// source position after 60 s of output, and pitch accuracy on a 440 Hz tone.
pub fn stretch_constraint_metrics(
    rate: u32,
    speed: f32,
    pitch_semitones: f32,
    constraint: RatioConstraint,
    output_seconds: usize,
) -> Result<ConstraintMetrics> {
    let parameters = Parameters {
        tempo: TempoRate::new(f64::from(speed))?,
        pitch: PitchRatio::from_semitones(f64::from(pitch_semitones))?,
        constraint,
    };
    parameters.validate()?;
    let config = SessionConfig {
        source_sample_rate: rate,
        output_sample_rate: rate,
        channels: 1,
        backend: Backend::Portable,
        parameters,
        ..Default::default()
    };
    let mut session = PreparedSession::new(config)?.activate();
    let target_frames = rate as usize * output_seconds;
    let zeros = [0.0f32; 2048];
    let mut block = vec![0.0f32; 4096];
    let mut output_frames = 0usize;
    for _ in 0..2_000_000 {
        if output_frames >= target_frames {
            break;
        }
        let report = session.advance(64);
        match report.status {
            ProcessStatus::Fault => {
                return fail(format!("timestretch constraint probe fault: {:?}", session.fault()));
            }
            ProcessStatus::NeedSource => {
                if let Some(request) = session.source_request() {
                    let n = request.frames.min(zeros.len());
                    if n == 0 {
                        session.finish_input()?;
                    } else {
                        session.supply(request, &zeros[..n])?;
                    }
                }
            }
            _ => {}
        }
        let take = (target_frames - output_frames).min(block.len());
        let stamp = session.read_output(&mut block[..take])?;
        if stamp.frames > 0 {
            session.acknowledge(stamp.consumed(stamp.frames)?)?;
            output_frames += stamp.frames;
        }
        if session.finished() && output_frames < target_frames {
            return fail("timestretch constraint probe finished before 60 s output");
        }
    }
    if output_frames < target_frames {
        return fail(format!(
            "timestretch constraint probe reached {output_frames} of {target_frames} frames"
        ));
    }
    let position_seconds = session.position() / f64::from(rate);
    let expected_source_seconds = output_seconds as f64 * f64::from(speed);
    let position_error_ms = (position_seconds - expected_source_seconds) * 1000.0;

    let tone_frames = rate as usize * 2;
    let tone: Vec<f32> = (0..tone_frames)
        .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / rate as f32).sin() * 0.5)
        .collect();
    let rendered = timestretch::render(
        &tone,
        SessionConfig {
            source_sample_rate: rate,
            output_sample_rate: rate,
            channels: 1,
            backend: Backend::Portable,
            parameters,
            ..Default::default()
        },
    )?;
    let freq = crate::util::estimate_frequency(&rendered.samples, rate);
    let expected_hz = 440.0 * 2f64.powf(f64::from(pitch_semitones) / 12.0);
    let pitch_cents = crate::util::cents_from(freq, expected_hz);
    Ok(ConstraintMetrics {
        position_seconds,
        position_error_ms,
        pitch_cents,
        achieved_stretch: rendered.report.parameters.achieved_stretch,
        achieved_pitch: rendered.report.parameters.achieved_pitch,
        output_frames,
    })
}

pub struct StretchDelay {
    pub api_input_latency: Option<usize>,
    pub api_output_latency: Option<usize>,
    pub startup_source_frames: Option<usize>,
    pub control_quantum_frames: Option<usize>,
    pub output_alignment_delay_frames: Option<usize>,
    pub measured_onset_frame: usize,
    pub burst_start_frame: usize,
    pub measured_delay_frames: isize,
}

pub struct StretchChange {
    pub requested_at_frame: u64,
    pub applied_at_frame: Option<u64>,
    pub applied_delay_frames: Option<i64>,
    pub audible_delay_frames: Option<i64>,
    pub single_period_delay_frames: Option<i64>,
    pub window_max_step: f64,
    pub natural_max_step: f64,
    pub click_ratio: f64,
    pub max_frequency_before_hz: f64,
    pub max_frequency_after_hz: f64,
    pub applied: Option<AppliedParameters>,
}

pub struct RingChange {
    pub in_block: usize,
    pub out_block: usize,
    pub ring_capacity_frames: usize,
    pub ring_frames_at_call: usize,
    pub pending_frames_at_call: usize,
    pub unacknowledged_frames_at_call: usize,
    pub commit_horizon_at_call: u64,
    pub call_consumed_frame: u64,
    pub applied_at_frame: Option<u64>,
    pub applied_delay_frames: Option<i64>,
    pub audible_at_frame: Option<usize>,
    pub audible_from_call_frames: Option<i64>,
    pub audible_from_call_ms: Option<f64>,
    pub single_period_from_applied_frames: Option<i64>,
    pub single_period_from_call_frames: Option<i64>,
    pub single_period_from_call_ms: Option<f64>,
    pub command_id: u64,
    pub applied: Option<AppliedParameters>,
}

pub struct TsStream {
    pub session: StreamSession,
    pub channels: usize,
    pub initial_timing: TimingInfo,
    next_command: u64,
    pub applied: Vec<AppliedParameters>,
    max_supply_frames: usize,
    max_commands: usize,
}

impl TsStream {
    pub fn new(rate: u32, channels: usize, speed: f32, pitch_semitones: f32) -> Result<Self> {
        Self::new_rates(rate, rate, channels, speed, pitch_semitones)
    }

    pub fn new_rates(
        source_rate: u32,
        output_rate: u32,
        channels: usize,
        speed: f32,
        pitch_semitones: f32,
    ) -> Result<Self> {
        Self::new_rates_with_frames(source_rate, output_rate, channels, speed, pitch_semitones, None)
    }

    pub fn new_with_source_frames(
        rate: u32,
        channels: usize,
        speed: f32,
        pitch_semitones: f32,
        source_frames: Option<u64>,
    ) -> Result<Self> {
        Self::new_rates_with_frames(rate, rate, channels, speed, pitch_semitones, source_frames)
    }

    pub fn new_rates_with_frames(
        source_rate: u32,
        output_rate: u32,
        channels: usize,
        speed: f32,
        pitch_semitones: f32,
        source_frames: Option<u64>,
    ) -> Result<Self> {
        let config = SessionConfig {
            source_sample_rate: source_rate,
            output_sample_rate: output_rate,
            channels,
            backend: Backend::Portable,
            source_access: SourceAccess::Seekable,
            source_frames,
            parameters: timestretch_parameters(speed, pitch_semitones)?,
            ..Default::default()
        };
        let max_commands = config.max_commands;
        let prepared = PreparedSession::new(config)?;
        let initial_timing = prepared.timing();
        let session = prepared.activate();
        Ok(Self {
            session,
            channels,
            initial_timing,
            next_command: 1,
            applied: Vec::with_capacity(max_commands),
            max_supply_frames: 2048,
            max_commands,
        })
    }

    pub fn set_max_supply_frames(&mut self, frames: usize) {
        self.max_supply_frames = frames.max(1);
    }

    pub fn schedule(&mut self, at_output_frame: u64, speed: f32, pitch_semitones: f32) -> Result<u64> {
        let id = self.next_command;
        self.next_command += 1;
        let params = timestretch_parameters(speed, pitch_semitones)?;
        self.session.schedule(id, at_output_frame, params)?;
        Ok(id)
    }

    pub fn seek(&mut self, target_source_frame: u64) -> Result<Epoch> {
        self.applied.clear();
        let epoch = self.session.seek(target_source_frame)?;
        Ok(epoch)
    }

    pub fn set_loop(&mut self, region: Option<(u64, u64)>) -> Result<Epoch> {
        self.applied.clear();
        let epoch = self.session.set_loop(region)?;
        Ok(epoch)
    }

    pub fn commit_horizon(&self) -> u64 {
        self.session.commit_horizon()
    }

    pub fn pending_frames(&self) -> usize {
        self.session.output_ready()
    }

    pub fn unacknowledged_frames(&self) -> usize {
        self.session.timing().unacknowledged_output_frames
    }

    pub fn acknowledge(&mut self, stamp: OutputStamp) -> Result<bool> {
        let receipt = stamp.consumed(stamp.frames)?;
        Ok(self.session.acknowledge(receipt)?)
    }

    pub fn acknowledge_frames(&mut self, end_frame: u64) -> Result<bool> {
        let epoch = self.session.epoch();
        Ok(self.session.acknowledge(OutputConsumption { epoch, end_frame })?)
    }

    /// Push source frames from the full `input` buffer (indexed by the
    /// session's requested `start_frame`) and pull output into `output`.
    /// Pending output is drained before more processing, so lookahead stays
    /// bounded by the caller's output capacity plus one work quantum. This
    /// method never acknowledges output: the host calls `acknowledge` or
    /// `acknowledge_frames` only after the device has consumed it.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<Moved> {
        let channels = self.channels;
        if !input.len().is_multiple_of(channels) || !output.len().is_multiple_of(channels) {
            return fail("interleaved buffer length is not a whole number of frames");
        }
        let in_frames = input.len() / channels;
        let out_cap = output.len() / channels;
        if out_cap == 0 {
            return Ok(Moved::default());
        }
        self.applied.clear();
        let mut used = 0usize;
        let mut made = 0usize;
        let mut first_stamp: Option<OutputStamp> = None;
        let mut idle = 0usize;
        let mut finished_input = false;
        for _ in 0..8192 {
            if made >= out_cap {
                break;
            }
            let mut progressed = false;

            // Drain already rendered output before asking the DSP for more.
            if self.session.output_ready() > 0 {
                let want = (out_cap - made).min(self.session.output_ready());
                let slice = &mut output[made * channels..(made + want) * channels];
                let stamp = self.session.read_output(slice)?;
                if stamp.frames > 0 {
                    if first_stamp.is_none() {
                        first_stamp = Some(stamp);
                    }
                    made += stamp.frames;
                    progressed = true;
                }
                while let Some(applied) = self.session.next_applied() {
                    if self.applied.len() < self.max_commands {
                        self.applied.push(applied);
                    }
                }
                if made >= out_cap || progressed {
                    if progressed {
                        idle = 0;
                        if made >= out_cap {
                            break;
                        }
                    }
                    continue;
                }
            }

            let report = self.session.advance(4);
            match report.status {
                ProcessStatus::Fault => {
                    return fail(format!("timestretch fault: {:?}", self.session.fault()));
                }
                ProcessStatus::NeedSource => {
                    if let Some(request) = self.session.source_request() {
                        let start = usize::try_from(request.start_frame)
                            .ok()
                            .and_then(|f| f.checked_mul(channels))
                            .ok_or_else(|| {
                                Box::new(std::io::Error::other("source request offset overflows"))
                                    as Box<dyn std::error::Error + Send + Sync>
                            })?;
                        let start_frame = start / channels;
                        let available = in_frames.saturating_sub(start_frame);
                        let n = request.frames.min(self.max_supply_frames).min(available);
                        if n > 0 && start + n * channels <= input.len() {
                            self.session.supply(request, &input[start..start + n * channels])?;
                            used += n;
                            progressed = true;
                        } else if !finished_input && available == 0 {
                            self.session.finish_input()?;
                            finished_input = true;
                            progressed = true;
                        }
                    }
                }
                ProcessStatus::NeedOutput | ProcessStatus::NeedAcknowledgement => {
                    break;
                }
                ProcessStatus::Finished | ProcessStatus::Rendered => {}
                ProcessStatus::Priming | ProcessStatus::Progress | ProcessStatus::Paused => {}
            }
            while let Some(applied) = self.session.next_applied() {
                if self.applied.len() < self.max_commands {
                    self.applied.push(applied);
                }
            }
            if progressed {
                idle = 0;
            } else if report.output_ready == 0 && report.status != ProcessStatus::NeedSource {
                idle += 1;
                if idle >= 4 {
                    break;
                }
            }
        }
        let stamp = first_stamp.map(|first| OutputStamp {
            epoch: first.epoch,
            start_frame: first.start_frame,
            frames: made,
        });
        Ok(Moved { used, made, stamp })
    }
}

fn burst_input(rate: u32, frames: usize, start: usize, burst_len: usize) -> Vec<f32> {
    let mut input = vec![0.0f32; frames];
    for (i, sample) in input.iter_mut().enumerate().skip(start).take(burst_len) {
        let t = (i - start) as f32 / rate as f32;
        // Start at phase pi/2 so frame `start` itself is already above the
        // onset threshold; the measured delay is then the true stream delay.
        *sample = 0.5 * (std::f32::consts::TAU * 1000.0 * t + std::f32::consts::FRAC_PI_2).sin();
    }
    input
}

fn find_onset(samples: &[f32], threshold: f32) -> Option<usize> {
    samples.iter().position(|s| s.abs() > threshold)
}

pub fn timestretch_delay(rate: u32) -> Result<StretchDelay> {
    let mut stream = TsStream::new(rate, 1, 1.0, 0.0)?;
    let timing = stream.initial_timing;
    let burst_start = 4800usize;
    let source = burst_input(rate, rate as usize * 2, burst_start, 200);
    let mut output: Vec<f32> = Vec::with_capacity(rate as usize * 2);
    let target = burst_start + rate as usize;
    let mut output_block = [0.0f32; 1024];
    for _ in 0..100_000 {
        if output.len() >= target {
            break;
        }
        let moved = stream.process(&source, &mut output_block)?;
        if let Some(stamp) = moved.stamp {
            stream.acknowledge(stamp)?;
        }
        output.extend_from_slice(&output_block[..moved.made]);
        if moved.used == 0 && moved.made == 0 {
            break;
        }
    }
    let onset = find_onset(&output, 0.02).unwrap_or(usize::MAX);
    Ok(StretchDelay {
        api_input_latency: None,
        api_output_latency: None,
        startup_source_frames: Some(timing.startup_source_frames),
        control_quantum_frames: Some(timing.control_quantum_frames),
        output_alignment_delay_frames: Some(timing.output_alignment_delay_frames),
        measured_onset_frame: onset,
        burst_start_frame: burst_start,
        measured_delay_frames: onset as isize - burst_start as isize,
    })
}

fn frequency_after_change(samples: &[f32], rate: u32, from_frame: usize, step: usize, window: usize) -> Option<usize> {
    let mut index = from_frame;
    let step = step.max(1);
    while index + window <= samples.len() {
        let f = crate::util::estimate_frequency(&samples[index..index + window], rate);
        if f > 468.0 {
            let next_start = index + step;
            if next_start + window <= samples.len() {
                let f2 = crate::util::estimate_frequency(&samples[next_start..next_start + window], rate);
                if f2 > 468.0 {
                    return Some(index);
                }
            }
            // A single window crossing the threshold is not confirmation:
            // keep scanning instead of returning the first transient estimate.
        }
        index += step;
    }
    None
}

fn first_period_after_change(samples: &[f32], rate: u32, from_frame: usize, threshold_hz: f64) -> Option<usize> {
    let mut valid = false;
    let mut crossings: [f64; 2] = [0.0; 2];
    for i in (from_frame.max(1))..samples.len() {
        let a = samples[i - 1] as f64;
        let b = samples[i] as f64;
        if a < 0.0 && b >= 0.0 && b - a > 1e-12 {
            let pos = (i - 1) as f64 + (-a) / (b - a);
            if valid {
                let period = pos - crossings[1];
                if period > 0.0 && f64::from(rate) / period > threshold_hz {
                    return Some(crossings[1] as usize);
                }
                crossings[1] = pos;
            } else {
                crossings[1] = pos;
                valid = true;
            }
        }
    }
    None
}

pub fn timestretch_change(rate: u32) -> Result<StretchChange> {
    let channels = 1usize;
    let frames = rate as usize * 8;
    let mut source = vec![0.0f32; frames];
    for (i, sample) in source.iter_mut().enumerate() {
        let t = i as f32 / rate as f32;
        *sample = 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
    }
    let mut stream = TsStream::new(rate, channels, 1.0, 0.0)?;
    let target = rate as usize * 6;
    let mut output: Vec<f32> = Vec::with_capacity(rate as usize * 7);
    let mut output_block = [0.0f32; 1024];
    let mut command_id: Option<u64> = None;
    let mut requested_at = 0u64;
    let mut applied_event: Option<AppliedParameters> = None;
    for _ in 0..100_000 {
        if output.len() >= target {
            break;
        }
        if command_id.is_none() && output.len() >= rate as usize * 2 {
            let at = stream.session.commit_horizon();
            let id = stream.schedule(at, 0.75, 2.0)?;
            command_id = Some(id);
            requested_at = at;
        }
        let moved = stream.process(&source, &mut output_block)?;
        if applied_event.is_none()
            && let Some(id) = command_id
        {
            applied_event = stream.applied.iter().find(|e| e.command_id == id).copied();
        }
        if let Some(stamp) = moved.stamp {
            stream.acknowledge(stamp)?;
        }
        output.extend_from_slice(&output_block[..moved.made]);
        if moved.used == 0 && moved.made == 0 {
            break;
        }
    }
    let applied_at = applied_event.map(|event| event.applied_at);
    let applied_delay = applied_at.map(|a| a as i64 - requested_at as i64);
    let base = applied_at.unwrap_or(requested_at) as usize;
    let window = rate as usize / 20; // 50 ms
    let win_lo = base.saturating_sub(window).max(1);
    let win_hi = (base + window).min(output.len());
    let window_max = max_adjacent_step(&output[win_lo.saturating_sub(1)..win_hi]);
    let pre_lo = win_lo.saturating_sub(rate as usize / 20).max(1);
    let pre_max = max_adjacent_step(&output[pre_lo.saturating_sub(1)..win_lo]);
    let post_hi = (win_hi + rate as usize / 20).min(output.len());
    let post_max = max_adjacent_step(&output[win_hi..post_hi]);
    let natural = pre_max.max(post_max);
    let before_len = base.min(output.len());
    let after_start = (base + rate as usize / 2).min(output.len());
    let before_freq = if before_len > 8192 {
        crate::util::estimate_frequency(&output[before_len - 8192..before_len], rate)
    } else {
        0.0
    };
    let after_freq = if after_start + 8192 <= output.len() {
        crate::util::estimate_frequency(&output[after_start..after_start + 8192], rate)
    } else {
        0.0
    };
    let audible = frequency_after_change(&output, rate, base, 512, 2048).map(|frame| frame as i64 - base as i64);
    let single_period = first_period_after_change(&output, rate, base, 468.0).map(|frame| frame as i64 - base as i64);
    Ok(StretchChange {
        requested_at_frame: requested_at,
        applied_at_frame: applied_at,
        applied_delay_frames: applied_delay,
        audible_delay_frames: audible,
        single_period_delay_frames: single_period,
        window_max_step: window_max,
        natural_max_step: natural,
        click_ratio: window_max / natural.max(1e-12),
        max_frequency_before_hz: before_freq,
        max_frequency_after_hz: after_freq,
        applied: applied_event,
    })
}

#[allow(clippy::too_many_arguments)]
fn pump_ring(
    stream: &mut TsStream,
    source: &[f32],
    ring_capacity: usize,
    out_block: usize,
    ring_frames: &mut usize,
    produced: &mut u64,
    output: &mut Vec<f32>,
    temp: &mut [f32],
    command_id: u64,
    applied: &mut Option<AppliedParameters>,
) -> Result<usize> {
    let mut added = 0usize;
    for _ in 0..100_000 {
        if *ring_frames >= ring_capacity {
            break;
        }
        let free = ring_capacity - *ring_frames;
        let cap = out_block.min(free);
        if cap == 0 {
            break;
        }
        let moved = stream.process(source, &mut temp[..cap])?;
        if command_id != 0 && applied.is_none() {
            *applied = stream.applied.iter().find(|e| e.command_id == command_id).copied();
        }
        if moved.made > 0 {
            output.extend_from_slice(&temp[..moved.made]);
            *ring_frames += moved.made;
            *produced += moved.made as u64;
            added += moved.made;
        }
        if moved.made == 0 && moved.used == 0 {
            break;
        }
    }
    Ok(added)
}

/// Measure call-to-sound latency in the playback shape AUD-03/DSP-04 use:
/// the host keeps a 200 ms ring (AUD-02), refills it only as the device drains
/// it, and schedules the change at `commit_horizon()`. The returned audible
/// frame is in output frames from the call; the ring fill is reported
/// separately so its contribution is explicit.
pub fn timestretch_ring_change(rate: u32, in_block: usize, out_block: usize) -> Result<RingChange> {
    if in_block == 0 || out_block == 0 {
        return fail("ring latency blocks must be positive");
    }
    let source_frames = rate as usize * 12;
    let mut source = vec![0.0f32; source_frames];
    for (i, sample) in source.iter_mut().enumerate() {
        let t = i as f32 / rate as f32;
        *sample = 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
    }
    let mut stream = TsStream::new_with_source_frames(rate, 1, 1.0, 0.0, Some(source_frames as u64))?;
    stream.set_max_supply_frames(in_block);
    let ring_capacity = rate as usize / 5; // 200 ms, matching AUD-02's ring target
    let mut ring_frames = 0usize;
    let mut produced = 0u64;
    let mut output = Vec::new();
    let mut temp = vec![0.0f32; out_block];
    let mut applied = None;
    pump_ring(
        &mut stream,
        &source,
        ring_capacity,
        out_block,
        &mut ring_frames,
        &mut produced,
        &mut output,
        &mut temp,
        0,
        &mut applied,
    )?;
    let ring_at_call = ring_frames;
    let pending_at_call = stream.pending_frames();
    let unacknowledged_at_call = stream.unacknowledged_frames();
    let call_frame = stream.commit_horizon();
    let command_id = stream.schedule(call_frame, 0.75, 2.0)?;
    let call_consumed = 0u64;
    let mut consumed = call_consumed;
    for _ in 0..100_000 {
        let take = out_block.min(ring_frames);
        if take == 0 {
            return fail("ring underrun while measuring parameter-change latency");
        }
        ring_frames -= take;
        consumed += take as u64;
        stream.acknowledge_frames(consumed)?;
        pump_ring(
            &mut stream,
            &source,
            ring_capacity,
            out_block,
            &mut ring_frames,
            &mut produced,
            &mut output,
            &mut temp,
            command_id,
            &mut applied,
        )?;
        if output.len() >= call_frame as usize + rate as usize * 2 && applied.is_some() {
            break;
        }
    }
    let applied_event = applied.ok_or_else(|| {
        Box::new(std::io::Error::other("ring latency command was never applied"))
            as Box<dyn std::error::Error + Send + Sync>
    })?;
    let applied_at = applied_event.applied_at;
    let audible = frequency_after_change(&output, rate, call_frame as usize, 512, 2048);
    let audible_frames = audible.map(|frame| frame as i64 - call_consumed as i64);
    let single_from_applied = first_period_after_change(&output, rate, applied_at as usize, 468.0)
        .map(|frame| frame as i64 - applied_at as i64);
    let single_from_call = single_from_applied.map(|delay| applied_at as i64 - call_consumed as i64 + delay);
    Ok(RingChange {
        in_block,
        out_block,
        ring_capacity_frames: ring_capacity,
        ring_frames_at_call: ring_at_call,
        pending_frames_at_call: pending_at_call,
        unacknowledged_frames_at_call: unacknowledged_at_call,
        commit_horizon_at_call: call_frame,
        call_consumed_frame: call_consumed,
        applied_at_frame: Some(applied_at),
        applied_delay_frames: Some(applied_at as i64 - call_frame as i64),
        audible_at_frame: audible,
        audible_from_call_frames: audible_frames,
        audible_from_call_ms: audible_frames.map(|frames| frames as f64 / f64::from(rate) * 1000.0),
        single_period_from_applied_frames: single_from_applied,
        single_period_from_call_frames: single_from_call,
        single_period_from_call_ms: single_from_call.map(|frames| frames as f64 / f64::from(rate) * 1000.0),
        command_id,
        applied: Some(applied_event),
    })
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SpeedBench {
    pub name: &'static str,
    pub elapsed_ms: f64,
    pub times_realtime: f64,
    pub input_frames: usize,
    pub output_frames: usize,
}

pub fn bench_stretcher(samples: &[f32], rate: u32, channels: usize) -> Result<Vec<SpeedBench>> {
    let input_frames = samples.len() / channels;
    let secs = input_frames as f64 / rate as f64;
    let mut results = Vec::new();
    let mut times = Vec::new();
    let mut out_frames = 0usize;
    for _ in 0..3 {
        let start = Instant::now();
        let (out, summary) = render_timestretch(samples, 0.75, 0.0, rate, channels)?;
        out_frames = summary.output_frames;
        std::hint::black_box(&out);
        times.push(start.elapsed());
    }
    let median = median_duration(times);
    results.push(SpeedBench {
        name: "timestretch",
        elapsed_ms: median.as_secs_f64() * 1000.0,
        times_realtime: secs / median.as_secs_f64(),
        input_frames,
        output_frames: out_frames,
    });
    #[cfg(feature = "signalsmith")]
    {
        let mut times = Vec::new();
        let mut sig_out_frames = 0usize;
        for _ in 0..3 {
            let start = Instant::now();
            let out = render_signalsmith(samples, 0.75, 0.0, rate, channels)?;
            sig_out_frames = out.len() / channels;
            std::hint::black_box(&out);
            times.push(start.elapsed());
        }
        let median = median_duration(times);
        results.push(SpeedBench {
            name: "signalsmith-stretch",
            elapsed_ms: median.as_secs_f64() * 1000.0,
            times_realtime: secs / median.as_secs_f64(),
            input_frames,
            output_frames: sig_out_frames,
        });
    }
    Ok(results)
}

#[cfg(feature = "signalsmith")]
pub fn render_signalsmith(
    input: &[f32],
    speed: f32,
    pitch_semitones: f32,
    rate: u32,
    channels: usize,
) -> Result<Vec<f32>> {
    if !input.len().is_multiple_of(channels) {
        return fail("signalsmith input not frame aligned");
    }
    let frames = input.len() / channels;
    let out_frames = (frames as f64 / speed as f64).round() as usize;
    let mut out = vec![0.0f32; out_frames * channels];
    let mut stretch = signalsmith_stretch::Stretch::preset_default(channels as u32, rate);
    stretch.set_transpose_factor_semitones(pitch_semitones, None);
    if !stretch.exact(input, &mut out) {
        return fail("signalsmith exact() returned false");
    }
    Ok(out)
}

#[cfg(feature = "signalsmith")]
pub fn signalsmith_delay(rate: u32) -> Result<StretchDelay> {
    let burst_start = 4800usize;
    let source = burst_input(rate, rate as usize * 2, burst_start, 200);
    let mut stretch = signalsmith_stretch::Stretch::preset_default(1, rate);
    let api_in = stretch.input_latency();
    let api_out = stretch.output_latency();
    let mut source_pos = 0usize;
    let mut output_pos = 0usize;
    let mut output: Vec<f32> = Vec::new();
    let mut in_block = vec![0.0f32; 1024];
    let mut out_block = vec![0.0f32; 1024];
    let target = burst_start + rate as usize;
    while output.len() < target {
        for (i, sample) in in_block.iter_mut().enumerate() {
            let idx = source_pos + i;
            *sample = if idx < source.len() { source[idx] } else { 0.0 };
        }
        stretch.process(&in_block, &mut out_block);
        output.extend_from_slice(&out_block);
        source_pos += 1024;
        output_pos += 1024;
        if source_pos >= source.len() && output_pos >= target {
            break;
        }
        if output_pos > target + rate as usize {
            break;
        }
    }
    let onset = find_onset(&output, 0.02).unwrap_or(usize::MAX);
    Ok(StretchDelay {
        api_input_latency: Some(api_in),
        api_output_latency: Some(api_out),
        startup_source_frames: None,
        control_quantum_frames: None,
        output_alignment_delay_frames: None,
        measured_onset_frame: onset,
        burst_start_frame: burst_start,
        measured_delay_frames: onset as isize - burst_start as isize,
    })
}

#[cfg(feature = "signalsmith")]
pub fn signalsmith_change(rate: u32) -> Result<StretchChange> {
    let mut stretch = signalsmith_stretch::Stretch::preset_default(1, rate);
    let change_block = 94usize;
    let change_frame = change_block * 1024;
    let mut source = vec![0.0f32; rate as usize * 8];
    for (i, sample) in source.iter_mut().enumerate() {
        let t = i as f32 / rate as f32;
        *sample = 0.5 * (std::f32::consts::TAU * 440.0 * t).sin();
    }
    let mut source_pos = 0usize;
    let mut output: Vec<f32> = Vec::with_capacity(rate as usize * 6);
    let target_blocks = (rate as usize * 6) / 1024;
    let mut in_block = vec![0.0f32; 1024];
    let mut out_block = vec![0.0f32; 1024];
    for block in 0..target_blocks {
        let speed = if block < change_block { 1.0 } else { 0.75 };
        if block == change_block {
            stretch.set_transpose_factor_semitones(2.0, None);
        }
        let in_len = if speed == 1.0 { 1024 } else { 768 };
        for (i, sample) in in_block[..in_len].iter_mut().enumerate() {
            let idx = source_pos + i;
            *sample = if idx < source.len() { source[idx] } else { 0.0 };
        }
        stretch.process(&in_block[..in_len], &mut out_block);
        source_pos += in_len;
        output.extend_from_slice(&out_block);
    }
    let base = change_frame.min(output.len());
    let window = rate as usize / 20;
    let win_lo = base.saturating_sub(window).max(1);
    let win_hi = (base + window).min(output.len());
    let window_max = max_adjacent_step(&output[win_lo.saturating_sub(1)..win_hi]);
    let pre_lo = win_lo.saturating_sub(rate as usize / 20).max(1);
    let pre_max = max_adjacent_step(&output[pre_lo.saturating_sub(1)..win_lo]);
    let post_hi = (win_hi + rate as usize / 20).min(output.len());
    let post_max = max_adjacent_step(&output[win_hi..post_hi]);
    let natural = pre_max.max(post_max);
    let before_freq = if base > 8192 {
        crate::util::estimate_frequency(&output[base - 8192..base], rate)
    } else {
        0.0
    };
    let after_start = (base + rate as usize / 2).min(output.len());
    let after_freq = if after_start + 8192 <= output.len() {
        crate::util::estimate_frequency(&output[after_start..after_start + 8192], rate)
    } else {
        0.0
    };
    let audible =
        frequency_after_change(&output, rate, base, 1024, 2048).map(|frame| frame as i64 - change_frame as i64);
    Ok(StretchChange {
        requested_at_frame: change_frame as u64,
        applied_at_frame: None,
        applied_delay_frames: None,
        audible_delay_frames: audible,
        single_period_delay_frames: None,
        window_max_step: window_max,
        natural_max_step: natural,
        click_ratio: window_max / natural.max(1e-12),
        max_frequency_before_hz: before_freq,
        max_frequency_after_hz: after_freq,
        applied: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_change_requires_a_confirming_second_window() {
        let rate = 48_000u32;
        let mut samples = vec![0.0f32; 8192];
        let tone = |start: usize, len: usize, freq: f32, dst: &mut [f32]| {
            for (i, sample) in dst[start..start + len].iter_mut().enumerate() {
                let t = i as f32 / rate as f32;
                *sample = (std::f32::consts::TAU * freq * t).sin() * 0.5;
            }
        };
        tone(0, 2048, 600.0, &mut samples);
        // 2048..4096 is silence: the first high window is not confirmed.
        tone(4096, 4096, 600.0, &mut samples);
        assert_eq!(
            frequency_after_change(&samples, rate, 0, 2048, 2048),
            Some(4096),
            "an unconfirmed first high window must not be returned"
        );
    }
}
