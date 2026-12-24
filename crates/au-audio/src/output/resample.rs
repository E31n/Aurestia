//! Sample-rate conversion between a source and an output device.

use rubato::Resampler as _;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync};

pub struct Resampler {
    from: u32,
    to: u32,
    channels: usize,
    inner: Option<Fft<f32>>,
    pending: Vec<f32>,
    scratch: Vec<f32>,
}

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Self {
        if from == 0 || to == 0 || channels == 0 {
            return Self {
                from,
                to,
                channels,
                inner: None,
                pending: Vec::new(),
                scratch: Vec::new(),
            };
        }
        if from == to {
            return Self {
                from,
                to,
                channels,
                inner: None,
                pending: Vec::new(),
                scratch: Vec::new(),
            };
        }

        let gcd = gcd_u32(from, to).max(1);
        let min_in = (from / gcd).max(1) as usize;
        let chunks = 512usize.div_ceil(min_in).max(1);
        let chunk_hint = chunks.saturating_mul(min_in);
        let inner = Fft::<f32>::new(from as usize, to as usize, chunk_hint, channels, FixedSync::Both).ok();
        let scratch_len = inner
            .as_ref()
            .map_or(0, |fft| fft.output_frames_max().saturating_mul(channels));
        Self {
            from,
            to,
            channels,
            inner,
            pending: Vec::new(),
            scratch: vec![0.0; scratch_len],
        }
    }

    /// Appends the resampled frames for `input` to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() || self.channels == 0 {
            return;
        }
        let Self {
            from,
            to,
            channels,
            inner,
            pending,
            scratch,
        } = self;
        if *from == *to {
            out.extend_from_slice(input);
            return;
        }
        let Some(inner) = inner.as_mut() else {
            return;
        };
        pending.extend_from_slice(input);
        process_chunks(inner, *channels, pending, scratch, out);
    }

    /// The filter delay in output frames.
    pub fn latency_frames(&self) -> usize {
        self.inner.as_ref().map_or(0, |fft| fft.output_delay())
    }
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let rest = a % b;
        a = b;
        b = rest;
    }
    a
}

fn process_chunks(
    inner: &mut Fft<f32>,
    channels: usize,
    pending: &mut Vec<f32>,
    scratch: &mut Vec<f32>,
    out: &mut Vec<f32>,
) {
    if channels == 0 {
        return;
    }
    loop {
        let input_frames = inner.input_frames_next();
        let available_frames = pending.len() / channels;
        if available_frames < input_frames {
            break;
        }
        let output_frames = inner.output_frames_next();
        let Some(input_samples) = input_frames.checked_mul(channels) else {
            break;
        };
        let Some(output_samples) = output_frames.checked_mul(channels) else {
            break;
        };
        if input_samples > pending.len() {
            break;
        }
        if scratch.len() < output_samples {
            scratch.resize(output_samples, 0.0);
        }
        let processed = {
            let Some(input_slice) = pending.get(..input_samples) else {
                break;
            };
            let Some(output_slice) = scratch.get_mut(..output_samples) else {
                break;
            };
            let input_adapter = match InterleavedSlice::new(input_slice, channels, input_frames) {
                Ok(adapter) => adapter,
                Err(_) => break,
            };
            let mut output_adapter = match InterleavedSlice::new_mut(output_slice, channels, output_frames) {
                Ok(adapter) => adapter,
                Err(_) => break,
            };
            inner.process_into_buffer(&input_adapter, &mut output_adapter, None)
        };
        let Ok((used_frames, made_frames)) = processed else {
            break;
        };
        let used_samples = used_frames.saturating_mul(channels);
        let made_samples = made_frames.saturating_mul(channels);
        if used_samples == 0 || used_samples > pending.len() || made_samples > output_samples {
            break;
        }
        if let Some(valid) = scratch.get(..made_samples) {
            out.extend_from_slice(valid);
        }
        pending.drain(..used_samples);
    }
}
