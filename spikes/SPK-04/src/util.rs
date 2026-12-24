use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub type Result<T, E = Box<dyn std::error::Error + Send + Sync>> = std::result::Result<T, E>;

pub fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(Box::new(std::io::Error::other(message.into())))
}

pub fn max_abs_diff(a: &[f32], b: &[f32]) -> f64 {
    a.iter()
        .zip(b.iter())
        .map(|(&x, &y)| (x as f64 - y as f64).abs())
        .fold(0.0, f64::max)
}

pub fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&x| (x as f64) * (x as f64)).sum();
    (sum / samples.len() as f64).sqrt()
}

pub fn snr_db(reference: &[f32], test: &[f32]) -> f64 {
    let len = reference.len().min(test.len());
    if len == 0 {
        return f64::NEG_INFINITY;
    }
    let mut signal = 0.0f64;
    let mut noise = 0.0f64;
    for i in 0..len {
        let r = reference[i] as f64;
        let t = test[i] as f64;
        signal += r * r;
        let d = r - t;
        noise += d * d;
    }
    if noise == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (signal / noise).log10()
}

/// Linear-interpolated positive-going zero-crossing frequency over the middle
/// 80% of a mono signal.
pub fn estimate_frequency(samples: &[f32], sample_rate: u32) -> f64 {
    let n = samples.len();
    if n < 256 {
        return 0.0;
    }
    let start = n / 10;
    let end = n - n / 10;
    let mut crossings = Vec::new();
    for i in (start + 1)..end {
        let a = samples[i - 1] as f64;
        let b = samples[i] as f64;
        if a < 0.0 && b >= 0.0 && (b - a) > 1e-12 {
            let frac = -a / (b - a);
            crossings.push((i - 1) as f64 + frac);
        }
    }
    if crossings.len() < 2 {
        return 0.0;
    }
    let mut periods: Vec<f64> = crossings.windows(2).map(|w| w[1] - w[0]).collect();
    periods.sort_by(f64::total_cmp);
    let median = periods[periods.len() / 2];
    if median <= 0.0 {
        0.0
    } else {
        sample_rate as f64 / median
    }
}

pub fn cents_from(freq_hz: f64, reference_hz: f64) -> f64 {
    if freq_hz <= 0.0 || reference_hz <= 0.0 {
        return f64::INFINITY;
    }
    1200.0 * (freq_hz / reference_hz).log2()
}

/// Sample-to-sample discontinuity at a join and the largest normal adjacent
/// step in a +/- 5 ms window around it.
pub struct SeamMetrics {
    pub jump: f64,
    pub local_max: f64,
    pub ratio: f64,
}

pub fn seam_metrics(samples: &[f32], join: usize, sample_rate: u32) -> SeamMetrics {
    let window = (sample_rate as usize) / 200; // 5 ms
    let lo = join.saturating_sub(window).max(1);
    let hi = (join + window).min(samples.len());
    let mut local_max = 0.0f64;
    for i in lo..hi {
        if i == join {
            continue;
        }
        local_max = local_max.max((samples[i] as f64 - samples[i - 1] as f64).abs());
    }
    let jump = if join > 0 && join < samples.len() {
        (samples[join] as f64 - samples[join - 1] as f64).abs()
    } else {
        0.0
    };
    SeamMetrics {
        jump,
        local_max,
        ratio: jump / local_max.max(1e-12),
    }
}

/// Count separated bursts above `threshold` with at least `min_silence`
/// samples between them. Used to detect doubled clicks after stretching.
pub fn detect_events(samples: &[f32], threshold: f32, min_silence: usize) -> Vec<usize> {
    let mut events = Vec::new();
    let mut active = false;
    let mut silent_run = 0usize;
    let mut event_start = 0usize;
    for (i, &s) in samples.iter().enumerate() {
        let loud = s.abs() > threshold;
        if loud {
            if !active {
                active = true;
                event_start = i;
            }
            silent_run = 0;
        } else if active {
            silent_run += 1;
            if silent_run >= min_silence {
                events.push(event_start);
                active = false;
                silent_run = 0;
            }
        }
    }
    if active {
        events.push(event_start);
    }
    events
}

pub fn max_adjacent_step(samples: &[f32]) -> f64 {
    samples
        .windows(2)
        .map(|w| (w[1] as f64 - w[0] as f64).abs())
        .fold(0.0, f64::max)
}

/// Phase difference in degrees of the right channel relative to the left for
/// a tone at `freq_hz`, using a DFT over the middle 80% of the signal.
pub fn tone_phase_difference(samples: &[f32], channels: usize, rate: u32, freq_hz: f64) -> f64 {
    if channels < 2 || samples.len() < channels * 32 {
        return f64::NAN;
    }
    let frames = samples.len() / channels;
    let start = frames / 10;
    let end = frames - frames / 10;
    let mut re = [0.0f64; 2];
    let mut im = [0.0f64; 2];
    for frame in start..end {
        let phase = std::f64::consts::TAU * freq_hz * frame as f64 / f64::from(rate);
        let c = phase.cos();
        let s = phase.sin();
        let l = samples[frame * channels] as f64;
        let r = samples[frame * channels + 1] as f64;
        re[0] += l * c;
        im[0] -= l * s;
        re[1] += r * c;
        im[1] -= r * s;
    }
    let phase_l = im[0].atan2(re[0]);
    let phase_r = im[1].atan2(re[1]);
    let mut diff = (phase_r - phase_l).to_degrees();
    while diff > 180.0 {
        diff -= 360.0;
    }
    while diff <= -180.0 {
        diff += 360.0;
    }
    diff
}

pub fn stereo_difference_rms(samples: &[f32], channels: usize) -> f64 {
    if channels < 2 || samples.len() < channels {
        return 0.0;
    }
    let frames = samples.len() / channels;
    let mut sum = 0.0f64;
    for frame in 0..frames {
        let l = samples[frame * channels] as f64;
        let r = samples[frame * channels + 1] as f64;
        sum += (l - r) * (l - r);
    }
    (sum / frames as f64).sqrt()
}

pub fn channel_difference(samples: &[f32], channels: usize, channel: usize) -> Vec<f32> {
    let mut out = Vec::new();
    if channel >= channels {
        return out;
    }
    let frames = samples.len() / channels;
    out.reserve(frames);
    for frame in 0..frames {
        out.push(samples[frame * channels + channel]);
    }
    for i in (1..out.len()).rev() {
        out[i] -= out[i - 1];
    }
    if !out.is_empty() {
        out[0] = 0.0;
    }
    out
}

pub struct CountingAlloc;

static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static ALLOCATED_BYTES: AtomicUsize = AtomicUsize::new(0);

fn record(size: usize) {
    if COUNTING.load(Ordering::Relaxed) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        ALLOCATED_BYTES.fetch_add(size, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(new_size);
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

pub fn start_alloc_count() {
    ALLOCATIONS.store(0, Ordering::Relaxed);
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::SeqCst);
}

pub fn stop_alloc_count() -> (usize, usize) {
    COUNTING.store(false, Ordering::SeqCst);
    (
        ALLOCATIONS.load(Ordering::SeqCst),
        ALLOCATED_BYTES.load(Ordering::SeqCst),
    )
}

/// Median of a set of durations.
pub fn median_duration(mut values: Vec<std::time::Duration>) -> std::time::Duration {
    values.sort();
    values[values.len() / 2]
}

pub fn le_bytes_to_f32s(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}
