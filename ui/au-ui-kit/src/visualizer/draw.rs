//! A few paths per trace or a batch of quads. Geometry is in logical pixels, including in small tiles.

mod grid;
mod radial;

use std::f32::consts::PI;

use au_contracts::widget::SpectrumLook;
use gpui_kit::{
    Background, Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, linear_color_stop, linear_gradient, point, px,
    size,
};

use super::curve::{smooth_open, trace_open, trace_spectrum};
use super::signal::{COLUMNS, ROWS, band, smooth_band};
use super::{DisplayFrame, Kind, Looked, Style};

struct Plot<'a> {
    frame: &'a DisplayFrame,
    origin: Point<Pixels>,
    w: f32,
    h: f32,
    count: usize,
    gain: f32,
    colors: [Hsla; 3],
    look: SpectrumLook,
    spin: f32,
}

impl Style for Kind {
    fn paint(
        &self,
        frame: &DisplayFrame,
        bounds: Bounds<Pixels>,
        bars: u8,
        sensitivity: f32,
        colors: [Hsla; 3],
        window: &mut Window,
    ) {
        self.with(SpectrumLook::default())
            .paint(frame, bounds, bars, sensitivity, colors, window);
    }
}

impl Style for Looked {
    fn paint(
        &self,
        frame: &DisplayFrame,
        bounds: Bounds<Pixels>,
        bars: u8,
        sensitivity: f32,
        colors: [Hsla; 3],
        window: &mut Window,
    ) {
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        // Each one-sided drawing has its own inset at the foot. Leave the
        // full canvas mask in place for strokes, tips and echoes at the axis.
        let mut origin = bounds.origin;
        let h = if self.center_baseline {
            let half = h * 0.5;
            let height = match self.kind {
                Kind::Bars => half / 0.92,
                Kind::Line | Kind::Fill => (half + 3.0).min(half / 0.85),
                Kind::Ascii => half / 0.95,
                Kind::Dots => half / 0.80,
                Kind::TextWave => half / 0.86,
                Kind::Led => half / 0.96,
                Kind::AsciiLine => half / 0.87,
                _ => h,
            };
            if self.look.flip {
                origin.y += px(h - height);
            }
            height
        } else {
            h
        };
        let plot = Plot {
            frame,
            origin,
            w,
            h,
            count: usize::from(bars.clamp(1, 128)).min(((w / 3.0) as usize).max(1)),
            gain: if sensitivity.is_finite() {
                sensitivity.clamp(0.0, 8.0)
            } else {
                1.0
            },
            colors: self.palette(colors, frame.rotation),
            look: self.look.clone().clamped(),
            spin: if self.rotate { frame.rotation } else { 0.0 },
        };
        match self.kind {
            Kind::Bars | Kind::Mirror => window.paint_layer(|window| plot.bars(window, self.kind == Kind::Mirror)),
            Kind::Ring => plot.ring(window),
            Kind::Burst => plot.burst(window),
            Kind::Wave => plot.wave(window),
            Kind::Strings => plot.strings(window),
            Kind::Dots => plot.dots(window),
            Kind::Ascii => plot.ascii(window),
            Kind::Spectrogram => window.paint_layer(|window| plot.spectrogram(window)),
            Kind::Line => plot.curve(window, false),
            Kind::Fill => plot.curve(window, true),
            Kind::Spokes => plot.spokes(window),
            Kind::Halo => plot.halo(window),
            Kind::Ridges => plot.ridges(window),
            Kind::Matrix => window.paint_layer(|window| plot.matrix(window)),
            Kind::Led => window.paint_layer(|window| plot.led(window)),
            Kind::AsciiLine => plot.ascii_line(window),
            Kind::TextWave => plot.text_wave(window),
        }
    }
}

fn gradient(from: Hsla, to: Hsla) -> Background {
    linear_gradient(120.0, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0))
}

fn vertical_gradient(top: Hsla, bottom: Hsla) -> Background {
    linear_gradient(180.0, linear_color_stop(top, 0.0), linear_color_stop(bottom, 1.0))
}

fn lerp_sample(values: &[f32], t: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let last = values.len() - 1;
    let pos = t.clamp(0.0, 1.0) * last as f32;
    let idx = (pos as usize).min(last);
    let frac = pos - idx as f32;
    let a = values[idx];
    let b = values[(idx + 1).min(last)];
    a + (b - a) * frac
}

fn paint(window: &mut Window, path: PathBuilder, color: impl Into<Background>) {
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl Plot<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let y = if self.look.flip { self.h - y } else { y };
        point(self.origin.x + px(x), self.origin.y + px(y))
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            // The corner that is at the top left in the end.
            origin: self.at(x, if self.look.flip { y + h } else { y }),
            size: size(px(w), px(h)),
        }
    }

    fn level(&self, values: &[f32], index: usize, count: usize) -> f32 {
        (band(values, index, count) * self.gain).min(1.0)
    }

    fn smooth_level(&self, values: &[f32], index: usize, count: usize) -> f32 {
        (smooth_band(values, index, count) * self.gain).min(1.0)
    }

    /// The level of one of `count` columns, beside each other.
    fn column(&self, values: &[f32], index: usize, count: usize) -> f32 {
        if !self.look.centred || count < 2 {
            return self.level(values, index, count);
        }
        let half = count.div_ceil(2);
        let from_middle = if index < half {
            half - 1 - index
        } else {
            index - count / 2
        };
        self.level(values, from_middle, half)
    }

    fn smooth_column(&self, values: &[f32], index: usize, count: usize) -> f32 {
        if !self.look.centred || count < 2 {
            return self.smooth_level(values, index, count);
        }
        let half = count.div_ceil(2);
        let from_middle = if index < half {
            half - 1 - index
        } else {
            index - count / 2
        };
        self.smooth_level(values, from_middle, half)
    }

    /// The length somebody has chosen, 1 is what the style does by itself.
    fn length(&self) -> f32 {
        f32::from(self.look.length) / 100.0
    }

    /// How much of its place a bar fills. `usual` is the share without a choice, twice the thickness leaves no gap.
    fn share(&self, usual: f32) -> f32 {
        let thickness = f32::from(self.look.thickness) / 100.0;
        if thickness <= 1.0 {
            usual * thickness
        } else {
            usual + (1.0 - usual) * (thickness - 1.0)
        }
    }

    /// The same for lines, which have no neighbours and may become three times as thick.
    fn stroke(&self, usual: f32) -> Pixels {
        let thickness = f32::from(self.look.thickness) / 100.0;
        px((usual * (thickness + (thickness - 1.0).max(0.0))).max(0.5))
    }

    fn tip_size(&self) -> f32 {
        f32::from(self.look.tip_size) / 100.0
    }

    fn body(&self, from: Hsla, to: Hsla) -> Background {
        gradient(from, if self.look.fade { to } else { from })
    }

    fn bars(&self, window: &mut Window, mirror: bool) {
        let step = self.w / self.count as f32;
        let share = self.share(0.73);
        let width = step * share;
        let cap = (step * 0.13).clamp(1.0, 4.0);
        let tip = cap * self.tip_size();
        let [gold, coral, blue] = self.colors;
        let baseline = if mirror { 0.5 } else { 0.92 } * self.h;
        let range = if mirror { 0.41 } else { 0.81 } * self.h * self.length();
        let rest = (self.h * 0.015).max(1.5);
        let highest = (baseline - if self.look.tips { cap + tip } else { 0.0 }).max(rest);
        for i in 0..self.count {
            let x = (i as f32 + (1.0 - share) * 0.5) * step;
            let height = (rest + range * self.column(self.frame.bars(), i, self.count)).min(highest);
            let peak = (rest + range * self.column(self.frame.peaks(), i, self.count)).min(highest);
            let tint = gold.blend(coral.opacity(i as f32 / self.count as f32));
            self.bar(window, x, baseline, width, height, true, (tint, tint.opacity(0.55)));
            if mirror {
                let ink = if self.look.echo {
                    (blue.opacity(0.8), blue.opacity(0.16))
                } else {
                    (tint, tint.opacity(0.55))
                };
                self.bar(window, x, baseline + cap, width, height, false, ink);
            }
            if self.look.tips && peak > rest {
                let marker = self.rect(x, baseline - peak - cap - tip, width, tip);
                let radius = px(width.min(tip) * 0.005 * f32::from(self.look.rounding));
                window.paint_quad(fill(marker, if mirror { gold } else { blue }).corner_radii(radius));
            }
        }
    }

    /// One bar from `foot` on, upwards or downwards, in one piece or in blocks.
    #[expect(clippy::too_many_arguments, reason = "a place, a size and a colour")]
    fn bar(&self, window: &mut Window, x: f32, foot: f32, width: f32, height: f32, up: bool, (from, to): (Hsla, Hsla)) {
        let round = |side: f32| px(side * 0.005 * f32::from(self.look.rounding));
        let place = |start: f32, tall: f32| {
            let y = if up { foot - start - tall } else { foot + start };
            self.rect(x, y, width, tall)
        };
        if !self.look.segments {
            let quad = fill(place(0.0, height), self.body(from, to)).corner_radii(round(width.min(height)));
            window.paint_quad(quad);
            return;
        }
        let block = (width * 0.45).clamp(3.0, 14.0);
        let step = block + (block * 0.3).max(1.0);
        let blocks = ((height / step).round() as usize).max(1);
        for n in 0..blocks {
            // The end is the strong side, as in a bar of one piece.
            let share = (n + 1) as f32 / blocks as f32;
            let ink = if self.look.fade {
                from.opacity((to.a / from.a.max(0.01)) * (1.0 - share) + share)
            } else {
                from
            };
            let quad = fill(place(n as f32 * step, block), ink).corner_radii(round(width.min(block)));
            window.paint_quad(quad);
        }
    }

    fn dots(&self, window: &mut Window) {
        let count = self.count.min(56);
        let step = self.w / count as f32;
        let diameter = (self.share(0.65) * step).min(self.h * 0.1 * self.share(1.0).max(1.0));
        let length = self.length();
        for i in 0..count {
            let height = self.column(self.frame.bars(), i, count);
            let peak = self.column(self.frame.peaks(), i, count);
            let x = (i as f32 + 0.5) * step;
            let y = |reach: f32, level: f32, d: f32| (self.h * (0.8 - reach * length * level)).max(d * 0.5);
            let d = diameter * (0.6 + height * 0.4);
            let tint = self.colors[0].blend(self.colors[1].opacity(height));
            let tip = (d * 0.42 * self.tip_size()).min(step);
            let shown = [
                Some((y(0.62, height, d), d, tint)),
                self.look
                    .echo
                    .then(|| (y(0.38, height, d), d * 0.55, self.colors[1].opacity(0.48))),
                self.look.tips.then(|| (y(0.69, peak, tip), tip, self.colors[2])),
            ];
            for (cy, width, color) in shown.into_iter().flatten() {
                let r = width * 0.5;
                window.paint_quad(fill(self.rect(x - r, cy - r, width, width), color).corner_radii(px(r)));
            }
        }
    }

    fn wave(&self, window: &mut Window) {
        let steps = (self.w as usize / 3).clamp(24, 127);
        let [first, middle, last] = self.colors;
        let layers = [
            // Delayed, upside-down, faint echo behind everything.
            (
                self.frame.wave_echo(),
                -0.26,
                0.0,
                (self.h * 0.003).clamp(0.9, 2.0),
                last.opacity(0.28),
                first.opacity(0.10),
            ),
            (
                self.frame.wave_mid(),
                0.30,
                0.02,
                (self.h * 0.004).clamp(1.1, 2.8),
                middle.opacity(0.62),
                last.opacity(0.45),
            ),
            (
                self.frame.wave(),
                0.35,
                0.0,
                (self.h * 0.0055).clamp(1.4, 3.8),
                first,
                middle,
            ),
        ];
        let mut pts = [point(px(0.0), px(0.0)); 128];
        let behind = if self.look.echo { 0 } else { layers.len() - 1 };
        for (samples, amp, offset, thickness, from, to) in layers.into_iter().skip(behind) {
            for (i, slot) in pts.iter_mut().take(steps + 1).enumerate() {
                let x = i as f32 / steps as f32;
                let taper = (PI * x).sin();
                let signal = (lerp_sample(samples, x) * self.gain).clamp(-1.0, 1.0);
                let y = (0.5 + taper * (offset + signal * amp * self.length())).clamp(0.01, 0.99);
                *slot = self.at(x * self.w, y * self.h);
            }
            let mut path = PathBuilder::stroke(self.stroke(thickness));
            trace_open(&mut path, &pts[..=steps], true);
            paint(window, path, gradient(from, to));
        }
    }

    fn strings(&self, window: &mut Window) {
        let lines = 5;
        let steps = (self.w as usize / 3).clamp(24, 127);
        let mut pts = [point(px(0.0), px(0.0)); 128];
        for line in 0..lines {
            let amplitude = self.smooth_level(self.frame.curve(), line, lines);
            let thickness = (self.h * 0.004).clamp(1.0, 5.0);
            for (i, slot) in pts.iter_mut().take(steps + 1).enumerate() {
                let x = i as f32 / steps as f32;
                let taper = (PI * x).sin();
                let harmonic = ((line + 1) as f32 * PI * x).sin();
                let base = 0.18 + line as f32 * 0.16;
                let y = base + harmonic * (0.012 + amplitude * 0.13 * self.length()) * taper;
                *slot = self.at(x * self.w, y * self.h);
            }
            let mut path = PathBuilder::stroke(self.stroke(thickness));
            trace_open(&mut path, &pts[..=steps], true);
            let color = self.colors[line % 3];
            paint(window, path, gradient(color, self.colors[(line + 1) % 3]));
        }
    }

    fn curve(&self, window: &mut Window, filled: bool) {
        let count = self.count.clamp(8, 128);
        let mut raw = [0.0_f32; 128];
        for (i, slot) in raw.iter_mut().take(count).enumerate() {
            *slot = self.smooth_column(self.frame.curve(), i, count);
        }
        let mut pass = [0.0_f32; 128];
        let mut smooth = [0.0_f32; 128];
        smooth_open(&raw, count, &mut pass);
        smooth_open(&pass, count, &mut smooth);

        let baseline = (self.h - 3.0).max(self.h * 0.85);
        let range = self.h * 0.84 * self.length();
        let mut pts = [point(px(0.0), px(0.0)); 128];
        let denom = (count - 1).max(1) as f32;
        for (i, slot) in pts.iter_mut().take(count).enumerate() {
            let x = (i as f32 / denom) * self.w;
            let y = (baseline - smooth[i] * range).max(2.0);
            *slot = self.at(x, y);
        }

        let [first, middle, last] = self.colors;
        let stroke = self.stroke((self.h * 0.0055).clamp(1.6, 3.6));
        if filled {
            let mut area = PathBuilder::fill();
            area.move_to(self.at(0.0, baseline));
            trace_spectrum(&mut area, &pts[..count], true);
            area.line_to(self.at(self.w, baseline));
            area.close();
            paint(
                window,
                area,
                if self.look.fade {
                    // The strong side is at the line, also upside down.
                    let ends = [first.opacity(0.42), middle.opacity(0.13)];
                    let [top, bottom] = if self.look.flip { [ends[1], ends[0]] } else { ends };
                    vertical_gradient(top, bottom)
                } else {
                    first.opacity(0.32).into()
                },
            );
        }
        if filled && self.look.echo {
            let mut floor = PathBuilder::stroke(px(1.0));
            floor.move_to(self.at(0.0, baseline));
            floor.line_to(self.at(self.w, baseline));
            paint(window, floor, last.opacity(0.18));
        } else if self.look.echo {
            let shift = (self.h * 0.022).clamp(2.0, 12.0) * if self.look.flip { -1.0 } else { 1.0 };
            let mut echo = [point(px(0.0), px(0.0)); 128];
            for i in 0..count {
                echo[i] = point(pts[i].x, pts[i].y + px(shift));
            }
            let mut trail = PathBuilder::stroke((stroke * 0.65).max(px(1.0)));
            trace_spectrum(&mut trail, &echo[..count], false);
            paint(window, trail, last.opacity(0.24));
        }

        let mut line = PathBuilder::stroke(stroke);
        trace_spectrum(&mut line, &pts[..count], false);
        paint(window, line, gradient(first, middle));
    }

    fn ridges(&self, window: &mut Window) {
        // Read the spectrogram back to front. The nearest ridge follows the
        // live envelope between the less frequent history updates.
        let lines = ((self.h / 7.0) as usize).clamp(4, COLUMNS);
        let mut points = [point(px(0.0), px(0.0)); ROWS];
        let stroke = self.stroke((self.h * 0.002).clamp(1.1, 2.4));
        let [far, mid, near] = self.colors;
        for line in 0..lines {
            let depth = line as f32 / (lines - 1) as f32;
            let column = self.frame.column(line * (COLUMNS - 1) / (lines - 1));
            let baseline = self.h * (0.26 + 0.68 * depth);
            let width = self.w * (0.72 + depth * 0.18);
            for (i, slot) in points.iter_mut().enumerate() {
                let t = i as f32 / (ROWS - 1) as f32;
                let level = if line + 1 == lines {
                    self.smooth_level(self.frame.curve(), i, ROWS)
                } else {
                    (column[i] * self.frame.history_gain * self.gain).min(1.0)
                };
                let taper = (PI * t).sin().powi(2);
                let lift = 0.16 * self.h * self.length() * taper * level;
                *slot = self.at(self.w * 0.5 + (t - 0.5) * width, baseline - lift);
            }
            let mut ridge = PathBuilder::stroke(stroke);
            trace_open(&mut ridge, &points, true);
            let tint = if depth < 0.5 {
                far.blend(mid.opacity(depth * 2.0))
            } else {
                mid.blend(near.opacity(depth * 2.0 - 1.0))
            };
            let alpha = if self.look.fade { 0.24 + 0.76 * depth } else { 1.0 };
            paint(window, ridge, tint.opacity(alpha));
        }
    }
}
