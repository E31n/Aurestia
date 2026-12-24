use crate::util::{Result, fail, max_adjacent_step, median_duration};
use std::time::Instant;
use timestretch::{
    AppliedParameters, Backend, Parameters, PitchRatio, PreparedSession, ProcessStatus, RatioConstraint, SessionConfig,
    StreamSession, TempoRate, TimingInfo,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct Moved {
    pub used: usize,
    pub made: usize,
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
    pub window_max_step: f64,
    pub natural_max_step: f64,
    pub click_ratio: f64,
    pub max_frequency_before_hz: f64,
    pub max_frequency_after_hz: f64,
}

pub struct TsStream {
    pub session: StreamSession,
    pub channels: usize,
    pub initial_timing: TimingInfo,
    next_command: u64,
    pub applied: Vec<AppliedParameters>,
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
        let config = SessionConfig {
            source_sample_rate: source_rate,
            output_sample_rate: output_rate,
            channels,
            backend: Backend::Portable,
            parameters: timestretch_parameters(speed, pitch_semitones)?,
            ..Default::default()
        };
        let prepared = PreparedSession::new(config)?;
        let initial_timing = prepared.timing();
        let session = prepared.activate();
        Ok(Self {
            session,
            channels,
            initial_timing,
            next_command: 1,
            applied: Vec::new(),
        })
    }

    pub fn schedule(&mut self, at_output_frame: u64, speed: f32, pitch_semitones: f32) -> Result<u64> {
        let id = self.next_command;
        self.next_command += 1;
        let params = timestretch_parameters(speed, pitch_semitones)?;
        self.session.schedule(id, at_output_frame, params)?;
        Ok(id)
    }

    /// Push available source frames a block at a time and pull output as soon
    /// as the session makes it. Returns how much of `input` was consumed and
    /// how many frames were written to `output`.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> Result<Moved> {
        let channels = self.channels;
        if !input.len().is_multiple_of(channels) || !output.len().is_multiple_of(channels) {
            return fail("interleaved buffer length is not a whole number of frames");
        }
        let in_frames = input.len() / channels;
        let out_cap = output.len() / channels;
        let mut used = 0usize;
        let mut made = 0usize;
        let mut idle = 0usize;
        for _ in 0..8192 {
            if made >= out_cap {
                break;
            }
            let report = self.session.advance(64);
            let mut progressed = false;
            match report.status {
                ProcessStatus::Fault => {
                    return fail(format!("timestretch fault: {:?}", self.session.fault()));
                }
                ProcessStatus::NeedSource if used < in_frames => {
                    if let Some(request) = self.session.source_request() {
                        let n = request.frames.min(in_frames - used);
                        if n > 0 {
                            let slice = &input[used * channels..(used + n) * channels];
                            self.session.supply(request, slice)?;
                            used += n;
                            progressed = true;
                        }
                    }
                }
                _ => {}
            }
            while let Some(applied) = self.session.next_applied() {
                self.applied.push(applied);
            }
            if self.session.output_ready() > 0 && made < out_cap {
                let slice = &mut output[made * channels..out_cap * channels];
                let stamp = self.session.read_output(slice)?;
                if stamp.frames > 0 {
                    self.session.acknowledge(stamp.consumed(stamp.frames)?)?;
                    made += stamp.frames;
                    progressed = true;
                }
            }
            if progressed {
                idle = 0;
            } else {
                idle += 1;
                if idle >= 4 {
                    break;
                }
            }
        }
        Ok(Moved { used, made })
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
    let mut source_pos = 0usize;
    let mut output: Vec<f32> = Vec::with_capacity(rate as usize * 2);
    let target = burst_start + rate as usize;
    let mut output_block = [0.0f32; 1024];
    for _ in 0..10000 {
        if output.len() >= target {
            break;
        }
        let end = (source_pos + 1024).min(source.len());
        let input_slice = if source_pos < end {
            &source[source_pos..end]
        } else {
            &source[source.len()..source.len()]
        };
        let moved = stream.process(input_slice, &mut output_block)?;
        source_pos += moved.used;
        output.extend_from_slice(&output_block[..moved.made]);
        if output.len() >= target {
            break;
        }
        if moved.used == 0 && moved.made == 0 && source_pos >= source.len() {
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
            return Some(index);
        }
        index += step;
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
    let mut source_pos = 0usize;
    let mut output: Vec<f32> = Vec::with_capacity(rate as usize * 7);
    let mut output_block = [0.0f32; 1024];
    let mut command_id: Option<u64> = None;
    let mut requested_at = 0u64;
    for _ in 0..10000 {
        if output.len() >= target {
            break;
        }
        if command_id.is_none() && output.len() >= rate as usize * 2 {
            let at = stream.session.commit_horizon() + 4096;
            let id = stream.schedule(at, 0.75, 2.0)?;
            command_id = Some(id);
            requested_at = at;
        }
        let end = (source_pos + 1024).min(source.len());
        let input_slice = if source_pos < end {
            &source[source_pos..end]
        } else {
            &source[source.len()..source.len()]
        };
        let moved = stream.process(input_slice, &mut output_block)?;
        source_pos += moved.used;
        output.extend_from_slice(&output_block[..moved.made]);
        if moved.used == 0 && moved.made == 0 {
            break;
        }
    }
    let applied = stream
        .applied
        .iter()
        .find(|event| Some(event.command_id) == command_id)
        .copied();
    let applied_at = applied.map(|event| event.applied_at);
    let applied_delay = applied_at.map(|a| a as i64 - requested_at as i64);

    let base = requested_at as usize;
    let window = rate as usize / 20; // 50 ms
    let win_lo = base.saturating_sub(window).max(1);
    let win_hi = (base + window).min(output.len());
    let window_max = max_adjacent_step(&output[win_lo.saturating_sub(1)..win_hi]);
    let pre_lo = win_lo.saturating_sub(rate as usize / 20).max(1);
    let pre_max = max_adjacent_step(&output[pre_lo.saturating_sub(1)..win_lo]);
    let post_hi = (win_hi + rate as usize / 20).min(output.len());
    let post_max = max_adjacent_step(&output[win_hi..post_hi]);
    let natural = pre_max.max(post_max);
    let before_len = (base).min(output.len());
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
    let audible =
        frequency_after_change(&output, rate, base, 512, 2048).map(|frame| frame as i64 - requested_at as i64);
    Ok(StretchChange {
        requested_at_frame: requested_at,
        applied_at_frame: applied_at,
        applied_delay_frames: applied_delay,
        audible_delay_frames: audible,
        window_max_step: window_max,
        natural_max_step: natural,
        click_ratio: window_max / natural.max(1e-12),
        max_frequency_before_hz: before_freq,
        max_frequency_after_hz: after_freq,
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
        window_max_step: window_max,
        natural_max_step: natural,
        click_ratio: window_max / natural.max(1e-12),
        max_frequency_before_hz: before_freq,
        max_frequency_after_hz: after_freq,
    })
}
