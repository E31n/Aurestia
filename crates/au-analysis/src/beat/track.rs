//! Period search, octave selection and beat tracking.

use super::{BeatGrid, Onset};

const MIN_BPM: f32 = 55.0;
const MAX_BPM: f32 = 210.0;

pub(super) fn grid(frames: &[Onset], fps: f32, delay: f32) -> BeatGrid {
    if frames.len() < fps as usize {
        return BeatGrid::default();
    }
    let pulse = envelope(frames);
    let (mut period, confidence) = tempo(&pulse, fps);
    if confidence <= 0.0 {
        return BeatGrid::default();
    }

    let mut tracker = Tracker::new(frames.len());
    // Follow the faster interpretation first. This preserves the evidence for
    // alternating kicks and snares even when only every other beat correlates.
    if period * 0.5 >= 60.0 * fps / MAX_BPM {
        period *= 0.5;
    }
    tracker.follow(&pulse, period);
    if period * 2.0 <= 60.0 * fps / MIN_BPM && slower(frames, &tracker.path) {
        period *= 2.0;
        tracker.follow(&pulse, period);
    }
    if tracker.path.len() < 3 {
        return BeatGrid::default();
    }

    let mut accents = [0.0; 4];
    let mut counts = [0; 4];
    let mut times = Vec::with_capacity(tracker.path.len());
    for (i, &beat) in tracker.path.iter().enumerate() {
        let onset = around(frames, beat);
        accents[i % 4] += onset.attack * (onset.low + 0.5 * onset.mid);
        counts[i % 4] += 1;
        let center = centroid(frames, beat);
        times.push(((center + 1.0 - delay) * 1000.0 / fps).round() as u32);
    }
    let mut downbeat = 0;
    for (accent, count) in accents.iter_mut().zip(counts) {
        *accent /= count.max(1) as f32;
    }
    for i in 1..4 {
        if accents[i] > accents[downbeat] {
            downbeat = i;
        }
    }
    BeatGrid {
        bpm: median_tempo(&times),
        confidence,
        beats_ms: times,
        downbeat: downbeat as u8,
    }
}

fn envelope(frames: &[Onset]) -> Vec<f32> {
    let peak = frames.iter().map(|f| f.attack).fold(1e-6, f32::max);
    let mut pulse = vec![0.0; frames.len()];
    // Let neighbouring frames vote together so sub-hop shifts don't destroy
    // the autocorrelation of sharp clicks.
    for (i, frame) in frames.iter().enumerate() {
        let strength = frame.strength() * (0.3 + 0.7 * frame.attack / peak);
        let start = i.saturating_sub(2);
        let end = (i + 3).min(frames.len());
        for (offset, value) in pulse[start..end].iter_mut().enumerate() {
            *value += strength * (3 - (start + offset).abs_diff(i)) as f32;
        }
    }
    let mean = pulse.iter().sum::<f32>() / pulse.len() as f32;
    let scale = (pulse.iter().copied().fold(0.0, f32::max) - mean).max(1e-6);
    for value in &mut pulse {
        *value = (*value - mean) / scale;
    }
    pulse
}

fn tempo(pulse: &[f32], fps: f32) -> (f32, f32) {
    let shortest = 60.0 * fps / MAX_BPM;
    let longest = 60.0 * fps / MIN_BPM;
    let mut correlation = vec![0.0; (4.0 * longest).ceil() as usize + 2];
    let power = pulse.iter().map(|v| v * v).sum::<f32>();
    if power < 1e-6 {
        return (0.0, 0.0);
    }
    for (lag, value) in correlation.iter_mut().enumerate().take(pulse.len()).skip(1) {
        *value = pulse[lag..].iter().zip(pulse).map(|(a, b)| a * b).sum::<f32>() / power;
    }
    let mut best = 0.0;
    let mut period = 0.0;
    let mut evidence = 0.0;
    // Fractional lags let successive teeth straddle different FFT hops.
    for step in (shortest * 8.0).ceil() as usize..=(longest * 8.0) as usize {
        let lag = step as f32 / 8.0;
        let mut comb = 0.0;
        for (i, weight) in [0.45, 0.27, 0.17, 0.11].into_iter().enumerate() {
            let x = lag * (i + 1) as f32;
            let j = x as usize;
            comb += weight * (correlation[j] + x.fract() * (correlation[j + 1] - correlation[j]));
        }
        let prior = (-0.12 * (lag / (fps * 0.5)).ln().powi(2)).exp();
        if comb * prior > best {
            best = comb * prior;
            period = lag;
            evidence = comb;
        }
    }
    (period, ((evidence - 0.08) / 0.62).clamp(0.0, 1.0))
}

struct Tracker {
    score: Vec<f32>,
    parent: Vec<usize>,
    path: Vec<usize>,
}

impl Tracker {
    fn new(len: usize) -> Self {
        Self {
            score: vec![0.0; len],
            parent: vec![0; len],
            path: Vec::with_capacity(len / 20 + 1),
        }
    }

    fn follow(&mut self, pulse: &[f32], period: f32) {
        // Ellis' dynamic program: reward onsets and penalise changes in log
        // interval. Keep unaccented states so the path can bridge a missed beat.
        let first = (period * 0.8) as usize;
        let last = (period * 1.2).ceil() as usize;
        // At ~100 frames/s the longest permitted step is 1.2 * 60 / 55 s.
        let mut penalty = [0.0; 160];
        for (i, cost) in penalty.iter_mut().enumerate().take(last + 1).skip(first) {
            *cost = 32.0 * (i as f32 / period).ln().powi(2);
        }
        let mut end = 0;
        for (i, &value) in pulse.iter().enumerate() {
            let mut best = 0.0;
            let mut parent = i;
            for (lag, cost) in penalty.iter().enumerate().take(last.min(i) + 1).skip(first) {
                let candidate = self.score[i - lag] - cost;
                if candidate > best {
                    best = candidate;
                    parent = i - lag;
                }
            }
            self.score[i] = best + value.max(-0.025);
            self.parent[i] = parent;
            if self.score[i] > self.score[end] {
                end = i;
            }
        }
        self.path.clear();
        loop {
            self.path.push(end);
            if self.parent[end] == end {
                break;
            }
            end = self.parent[end];
        }
        self.path.reverse();
    }
}

fn around(frames: &[Onset], beat: usize) -> Onset {
    let mut sum = Onset::default();
    for frame in &frames[beat.saturating_sub(2)..(beat + 3).min(frames.len())] {
        sum.low += frame.low;
        sum.mid += frame.mid;
        sum.high += frame.high;
        sum.attack += frame.attack * frame.attack;
    }
    sum
}

fn slower(frames: &[Onset], path: &[usize]) -> bool {
    // A strong high band alone is often a subdivision. Give a bass onset or
    // a broadband snare more weight, subtracting activity between pulses.
    let weight = |f: Onset| (f.low + 0.65 * f.mid + 0.2 * f.high) * f.attack.sqrt();
    let mut phase = [0.0; 2];
    let mut count = [0; 2];
    for (i, pair) in path.windows(2).enumerate() {
        let on = weight(around(frames, pair[0]));
        let between = weight(around(frames, usize::midpoint(pair[0], pair[1])));
        phase[i % 2] += (on - between).max(0.0);
        count[i % 2] += 1;
    }
    for (value, n) in phase.iter_mut().zip(count) {
        *value /= n.max(1) as f32;
    }
    phase[0].min(phase[1]) < 0.32 * phase[0].max(phase[1])
}

fn centroid(frames: &[Onset], beat: usize) -> f32 {
    let mut sum = 0.0;
    let mut mass = 0.0;
    let start = beat.saturating_sub(2);
    for (i, frame) in frames.iter().enumerate().take(beat + 3).skip(start) {
        let weight = frame.strength();
        sum += i as f32 * weight;
        mass += weight;
    }
    if mass > 0.0 { sum / mass } else { beat as f32 }
}

fn median_tempo(times: &[u32]) -> f32 {
    // Measure across several beats to reduce hop quantisation while retaining
    // local changes in tempo. An even span cancels alternating attack delays.
    let span = (times.len() - 1).min(8);
    let mut lengths: Vec<_> = times.windows(span + 1).map(|w| w[span] - w[0]).collect();
    let middle = lengths.len() / 2;
    let (_, median, _) = lengths.select_nth_unstable(middle);
    60000.0 * span as f32 / (*median).max(1) as f32
}
