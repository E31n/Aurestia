//! A few paths per trace or a batch of quads. Geometry is in logical pixels, including in small tiles.

use std::f32::consts::{PI, TAU};

use au_contracts::widget::SpectrumLook;
use gpui_kit::{
    Background, Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, linear_color_stop, linear_gradient, point, px,
    size,
};

use super::curve::{glyph, smooth_closed, smooth_open, trace_closed, trace_open};
use super::signal::{COLUMNS, ROWS, band};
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
        let plot = Plot {
            frame,
            origin: bounds.origin,
            w,
            h,
            count: usize::from(bars.clamp(1, 128)).min(((w / 3.0) as usize).max(1)),
            gain: if sensitivity.is_finite() {
                sensitivity.clamp(0.0, 8.0)
            } else {
                1.0
            },
            colors,
            look: self.look.clone().clamped(),
            spin: if self.rotate { frame.elapsed() * 0.22 } else { 0.0 },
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
        let highest = baseline - if self.look.tips { cap + tip } else { 0.0 };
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

    /// The radius of the hole, and how long a ray may be of what it is by itself, so that it stays inside.
    fn hole(&self, side: f32) -> (f32, f32) {
        let hole = f32::from(self.look.hole) / 100.0;
        let widest = side * 0.27 * hole;
        let wanted = side * (0.042 + 0.19 * self.length());
        let fits = ((side * 0.498 - widest) / wanted).min(1.0);
        (side * (0.24 + self.frame.bass() * 0.03) * hole, fits)
    }

    fn ring(&self, window: &mut Window) {
        let side = self.w.min(self.h);
        let raw_n = self.count.clamp(16, 96).min(((side * 0.55) as usize).max(16));
        let n = (raw_n & !1).max(16);
        let half = n / 2;
        let step = TAU / n as f32;
        let (inner, fits) = self.hole(side);
        let reach = 0.19 * self.length();
        let ray = |index: f32, radius: f32| {
            // Half a step on, so that both sides are the same. The bass is at the top unless rotating.
            let (sin, cos) = ((index + 0.5) * step + self.spin).sin_cos();
            self.at(self.w * 0.5 + radius * sin, self.h * 0.5 - radius * cos)
        };

        // Mirror left to right so both sides meet cleanly with no seam.
        let mut raw = [0.0_f32; 96];
        for (i, raw) in raw.iter_mut().enumerate().take(n) {
            let mirrored = if i < half { i } else { n - 1 - i };
            let level = self.level(self.frame.bars(), mirrored, half);
            *raw = level.powf(0.7);
        }
        let mut smooth = [0.0_f32; 96];
        smooth_closed(&raw, n, &mut smooth);

        let mut outer = [point(px(0.0), px(0.0)); 96];
        let mut echo = [point(px(0.0), px(0.0)); 96];
        let mut hole = [point(px(0.0), px(0.0)); 96];
        for i in 0..n {
            let k = i as f32;
            let lifted = smooth[i];
            let r = inner + side * fits * (0.025 + lifted * reach);
            let r_echo = inner + side * fits * (0.012 + lifted * reach * 0.55);
            outer[i] = ray(k, r);
            echo[i] = ray(k, r_echo);
            hole[i] = ray(k, inner);
        }

        let [first, middle, last] = self.colors;
        let mut body = PathBuilder::fill();
        trace_closed(&mut body, &outer[..n], false);
        trace_closed(&mut body, &hole[..n], true);
        paint(window, body, self.body(first.opacity(0.68), middle.opacity(0.55)));

        if self.look.echo {
            let mut inner_echo = PathBuilder::stroke(self.stroke((side * 0.0022).max(1.0)));
            trace_closed(&mut inner_echo, &echo[..n], false);
            paint(window, inner_echo, last.opacity(0.32));
        }
        if self.look.tips {
            let mut rim = PathBuilder::stroke(px((side * 0.0032).max(1.0) * self.tip_size()));
            trace_closed(&mut rim, &outer[..n], false);
            paint(window, rim, last.opacity(0.92));
        }
    }

    fn burst(&self, window: &mut Window) {
        let side = self.w.min(self.h);
        let n = self.count.clamp(12, 96).min(((side * 0.55) as usize).max(12));
        let half = (n / 2).max(1);
        let step = TAU / n as f32;
        let (inner, fits) = self.hole(side);
        let reach = 0.19 * self.length();
        let ray = |index: f32, radius: f32| {
            // Half a step on, so that both sides are the same. The bass is at the top unless rotating.
            let (sin, cos) = ((index + 0.5) * step + self.spin).sin_cos();
            self.at(self.w * 0.5 + radius * sin, self.h * 0.5 - radius * cos)
        };

        let mut body = PathBuilder::fill();
        let mut rim = PathBuilder::stroke(px((side * 0.003).max(1.0) * self.tip_size()));
        let wide = self.share(0.68) * 0.5;
        for i in 0..n {
            let k = i as f32;
            let mirrored = if i < half { i } else { (n - 1 - i).min(half - 1) };
            let level = self.level(self.frame.bars(), mirrored, half).powf(0.7);
            let peak = self.level(self.frame.peaks(), mirrored, half).powf(0.7);
            let r = inner + side * fits * (0.025 + level * reach);
            body.move_to(ray(k - wide, inner));
            body.line_to(ray(k - wide, r));
            body.line_to(ray(k + wide, r));
            body.line_to(ray(k + wide, inner));
            body.close();
            let tip = (inner + side * fits * (0.042 + peak * reach)).max(r + side * 0.012);
            rim.move_to(ray(k - wide * 0.7, tip));
            rim.line_to(ray(k + wide * 0.7, tip));
        }

        let [first, middle, last] = self.colors;
        paint(window, body, self.body(first, middle));
        if self.look.tips {
            paint(window, rim, last);
        }
        if !self.look.echo {
            return;
        }

        // Expanding fading ring on each beat.
        const CIRCLE_PTS: usize = 48;
        let mut ring_pts = [point(px(0.0), px(0.0)); CIRCLE_PTS];
        for &progress in self.frame.pulses() {
            if progress <= 0.0 {
                continue;
            }
            let r = inner + side * (0.04 + progress * 0.24);
            let alpha = (1.0 - progress).powi(2) * 0.65;
            let width = (side * 0.0028 * (1.0 - progress * 0.4)).max(1.0);
            for (i, slot) in ring_pts.iter_mut().enumerate() {
                let (sin, cos) = (i as f32 * (TAU / CIRCLE_PTS as f32)).sin_cos();
                *slot = self.at(self.w * 0.5 + r * sin, self.h * 0.5 - r * cos);
            }
            let mut pulse = PathBuilder::stroke(px(width));
            trace_closed(&mut pulse, &ring_pts, false);
            paint(window, pulse, last.opacity(alpha));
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
                let index = i * (samples.len() - 1) / steps;
                let signal = (samples[index] * self.gain).clamp(-1.0, 1.0);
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
            let amplitude = self.level(self.frame.bars(), line, lines);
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
            *slot = self.column(self.frame.bars(), i, count);
        }
        let mut smooth = [0.0_f32; 128];
        smooth_open(&raw, count, &mut smooth);

        let baseline = self.h * 0.86;
        let range = self.h * 0.70 * self.length();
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
            trace_open(&mut area, &pts[..count], false);
            area.line_to(self.at(self.w, baseline));
            area.close();
            paint(
                window,
                area,
                if self.look.fade {
                    // The strong side is at the line, also upside down.
                    let ends = [first.opacity(0.48), middle.opacity(0.02)];
                    let [top, bottom] = if self.look.flip { [ends[1], ends[0]] } else { ends };
                    vertical_gradient(top, bottom)
                } else {
                    first.opacity(0.48).into()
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
            trace_open(&mut trail, &echo[..count], true);
            paint(window, trail, last.opacity(0.24));
        }

        let mut line = PathBuilder::stroke(stroke);
        trace_open(&mut line, &pts[..count], true);
        paint(window, line, gradient(first, middle));
    }

    // Small vector glyphs (. - + = #) following the smoothed curve. No text shaping.
    fn text_wave(&self, window: &mut Window) {
        let n = self.count.clamp(4, 96).min(((self.w / 9.0) as usize).max(4));
        let mut raw = [0.0_f32; 96];
        for (i, slot) in raw.iter_mut().take(n).enumerate() {
            *slot = self.column(self.frame.bars(), i, n);
        }
        let mut smooth = [0.0_f32; 96];
        smooth_open(&raw, n, &mut smooth);

        let dx = self.w / n as f32;
        let unit = (dx * 0.15).clamp(0.75, 4.5);
        let baseline = self.h * 0.86;
        let range = self.h * 0.70 * self.length();
        let row = (unit * 8.0).min(self.h * 0.16);
        let mut paths = self
            .colors
            .map(|_| PathBuilder::stroke(self.stroke((unit * 0.8).max(0.8))));
        for (i, level) in smooth.iter().take(n).enumerate() {
            let x = (i as f32 + 0.5) * dx;
            let top = (baseline - level * range).max(unit * 2.0);
            // The curve itself, and under it a few rows that get lighter.
            for depth in 0..4_usize {
                let y = top + depth as f32 * row;
                if depth > 0 && (y > baseline || !self.look.echo) {
                    break;
                }
                let density = ((level * 4.9) as usize + 1).saturating_sub(depth);
                glyph(&mut paths[depth.min(2)], |a, b| self.at(a, b), x, y, unit, density);
            }
        }
        for (path, color) in paths.into_iter().zip(self.colors) {
            paint(window, path, color);
        }
    }

    // Small vector glyphs (. - + = #) in three paths. No text shaping, font fallback or per-cell elements.
    fn ascii(&self, window: &mut Window) {
        let n = self.count.min(36).min(((self.w / 7.0) as usize).max(1));
        let dx = self.w / n as f32;
        let rows = ((self.h / (dx * 1.25)) as usize).clamp(3, 12);
        let dy = self.h * 0.9 / rows as f32;
        let unit = dx.min(dy) * 0.118;
        let mut paths = self
            .colors
            .map(|_| PathBuilder::stroke(self.stroke((unit * 0.95).max(0.8))));
        for i in 0..n {
            let level = (self.column(self.frame.bars(), i, n) * self.length()).min(1.0);
            let height = level * (rows - 1) as f32;
            for j in 0..=height.round() as usize {
                let x = (i as f32 + 0.5) * dx;
                let y = 0.95 * self.h - (j as f32 + 0.5) * dy;
                let density = ((height - j as f32 + 0.5) * 1.1) as usize;
                glyph(
                    &mut paths[(j * 3 / rows).min(2)],
                    |px_x, px_y| self.at(px_x, px_y),
                    x,
                    y,
                    unit,
                    density,
                );
            }
        }
        for (path, color) in paths.into_iter().zip(self.colors) {
            paint(window, path, color);
        }
    }

    fn spectrogram(&self, window: &mut Window) {
        let dx = self.w / COLUMNS as f32;
        let dy = self.h * 0.86 / ROWS as f32;
        let [high, mid, low] = self.colors;
        let scale = [low.opacity(0.12), low.opacity(0.35), low, mid.opacity(0.8), mid, high];
        for x in 0..COLUMNS {
            let column = self.frame.column(x);
            let shade = |y: usize| {
                let strength = (column[y] * self.frame.history_gain * self.gain).clamp(0.0, 1.0);
                (strength.sqrt() * 5.99) as usize
            };
            // Adjacent rows with the same ink form a single rectangle.
            let mut start = 0;
            while start < ROWS {
                let color = shade(start);
                let mut end = start + 1;
                while end < ROWS && shade(end) == color {
                    end += 1;
                }
                if color != 0 || start == 0 {
                    let top = if color == 0 { 1 } else { end };
                    let rect = self.rect(
                        x as f32 * dx,
                        self.h * 0.93 - top as f32 * dy,
                        dx,
                        (top - start) as f32 * dy,
                    );
                    window.paint_quad(fill(rect, scale[color]));
                }
                start = end;
            }
        }
    }
}
