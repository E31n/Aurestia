//! Each string has a local horizontal axis. Scaling perpendicular to it keeps
//! both ends fixed, even on the shortest portrait layout.

use std::time::Duration;

use au_contracts::audio::PcmTap;
use gpui_kit::{
    Bounds, Div, Easing, Hsla, ParentElement as _, Pixels, Point, Styled as _, TimedTransformation, Transformation,
    div, point, px, radians, size, svg,
};

type At = Point<Pixels>;

#[derive(Clone, Copy)]
pub struct StringLine {
    pub start: At,
    pub end: At,
}

impl StringLine {
    pub fn middle(self) -> At {
        (self.start + self.end) * 0.5
    }

    pub fn amplitude(self, level: f32, since_pluck_ms: Option<u64>) -> f32 {
        let pluck = since_pluck_ms.map_or(0., |ms| (1. - ms as f32 / 700.).max(0.).powi(2));
        let length = (self.end.x - self.start.x).as_f32().abs();
        (length * 0.035).min(26.) * (level.clamp(0., 1.) + pluck)
    }

    fn crosses(self, from: At, to: At) -> bool {
        let cross = |a: At, b: At| a.x.as_f32() * b.y.as_f32() - a.y.as_f32() * b.x.as_f32();
        let along = self.end - self.start;
        let drag = to - from;
        let divisor = cross(along, drag);
        if divisor.abs() < f32::EPSILON {
            return false;
        }
        let t = cross(from - self.start, drag) / divisor;
        let u = cross(from - self.start, along) / divisor;
        (0.0..=1.).contains(&t) && u > 0. && u <= 1.
    }

    fn draw(self, band: usize, amplitude: f32, ink: Hsla) -> Div {
        let delta = self.end - self.start;
        let (x, y) = (delta.x.as_f32(), delta.y.as_f32());
        let length = x.hypot(y).max(1.);
        // Reuse atlas entries instead of retaining a new path for every sample.
        let amplitude = amplitude.round();
        let half = amplitude + 2.;
        let height = 2. * half;
        let mid = length / 2.;
        let bend = half - 2. * amplitude;
        let data = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {length} {height}"><path d="M0 {half} Q{mid} {bend} {length} {half}" stroke="black" stroke-width="1.6" fill="none"/></svg>"#
        );
        let mut icon = svg().data(data.as_bytes()).size_full().text_color(ink);
        let rest = Transformation::rotate(radians(y.atan2(x)));
        icon = if amplitude > 0.1 {
            icon.with_timed_transformation(
                TimedTransformation::new(Duration::from_millis(780 - band as u64 * 95))
                    .from(rest.with_scaling(size(1., 0.38)))
                    .to(rest)
                    .alternate()
                    .with_easing(Easing::EaseInOut)
                    .with_max_fps(30.),
            )
        } else {
            icon.with_transformation(rest)
        };
        let center = self.middle();
        div()
            .absolute()
            .left(center.x - px(mid))
            .top(center.y - px(half))
            .w(px(length))
            .h(px(height))
            .child(icon)
    }
}

#[derive(Clone, Copy)]
pub struct Strings {
    pub lines: [StringLine; 5],
}

impl Strings {
    pub fn new(view: Bounds<Pixels>, end: At) -> Self {
        Self {
            lines: std::array::from_fn(|i| StringLine {
                start: view.origin + point(px(0.), view.size.height * (0.32 + 0.068 * i as f32)),
                end,
            }),
        }
    }

    pub fn crossed(self, from: At, to: At) -> [bool; 5] {
        self.lines.map(|line| line.crosses(from, to))
    }
}

#[derive(Default)]
pub(super) struct Resonance {
    pub strings: Option<Strings>,
    plucked: [Option<u64>; 5],
    levels: [f32; 5],
    sampled: Option<u64>,
}

impl Resonance {
    pub fn pluck(&mut self, from: At, to: At, now: u64) -> bool {
        let Some(strings) = self.strings else { return false };
        let mut changed = false;
        for (time, crossed) in self.plucked.iter_mut().zip(strings.crossed(from, to)) {
            if crossed {
                *time = Some(now);
                changed = true;
            }
        }
        changed
    }

    /// Sample on position notifications only. Continuous motion between
    /// notifications belongs to the five timed transforms.
    pub fn sample(&mut self, tap: Option<&dyn PcmTap>, now: u64) -> bool {
        if self.strings.is_none() || self.sampled.is_some_and(|last| now.saturating_sub(last) < 120) {
            return false;
        }
        self.sampled = Some(now);
        let next = tap.map_or([0.; 5], bands);
        let changed = self.levels != next || self.plucked.iter().any(Option::is_some);
        self.levels = next;
        for time in &mut self.plucked {
            if time.is_some_and(|ms| now.saturating_sub(ms) >= 700) {
                *time = None;
            }
        }
        changed
    }

    pub fn draw(&self, view: Bounds<Pixels>, strings: Strings, now: u64, beat: f32, ink: Hsla) -> Div {
        let mut layer = div().absolute().inset_0();
        for (i, line) in strings.lines.iter().enumerate() {
            let age = self.plucked[i].map(|ms| now.saturating_sub(ms));
            let amp = line.amplitude(self.levels[i] * beat, age);
            let local = StringLine {
                start: line.start - view.origin,
                end: line.end - view.origin,
            };
            layer = layer.child(local.draw(i, amp, ink.opacity(if i == 2 { 0.78 } else { 0.38 })));
        }
        layer
    }
}

// Four low-pass boundaries split the rolling mono snapshot into five bands.
// Only their envelopes are needed, without a continuously running spectrum view.
fn bands(tap: &dyn PcmTap) -> [f32; 5] {
    let mut samples = [0.; 4096];
    let info = tap.latest(&mut samples);
    if !info.playing || info.sample_rate_hz == 0 || info.written == 0 {
        return [0.; 5];
    }
    let n = samples.len().min(info.written as usize);
    let gains =
        [140., 500., 2000., 6500.].map(|hz| 1. - (-std::f32::consts::TAU * hz / info.sample_rate_hz as f32).exp());
    let mut low = [0.; 4];
    let mut energy = [0.; 5];
    for &sample in &samples[..n] {
        let mut previous = 0.;
        for i in 0..4 {
            low[i] += gains[i] * (sample - low[i]);
            energy[i] += (low[i] - previous).powi(2);
            previous = low[i];
        }
        energy[4] += (sample - previous).powi(2);
    }
    energy.map(|sum| ((sum / n as f32).sqrt() * 8.).clamp(0., 1.))
}
