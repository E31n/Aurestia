//! A few paths per trace or a batch of quads. Geometry is in logical pixels, including in small tiles.

use std::f32::consts::{PI, TAU};

use gpui_kit::{
    Background, Bounds, Hsla, PathBuilder, Pixels, Point, Window, fill, linear_color_stop, linear_gradient, point, px,
    size,
};

use super::signal::{COLUMNS, ROWS, band};
use super::{DisplayFrame, Kind, Style};

struct Plot<'a> {
    frame: &'a DisplayFrame,
    origin: Point<Pixels>,
    w: f32,
    h: f32,
    count: usize,
    gain: f32,
    colors: [Hsla; 3],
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
        };
        match self {
            Self::Bars | Self::Mirror => window.paint_layer(|window| plot.bars(window, *self == Self::Mirror)),
            Self::Ring | Self::Burst => plot.radial(window, *self == Self::Burst),
            Self::Wave | Self::Strings => plot.traces(window, *self == Self::Strings),
            Self::Dots => plot.dots(window),
            Self::Ascii => plot.ascii(window),
            Self::Spectrogram => window.paint_layer(|window| plot.spectrogram(window)),
        }
    }
}

fn gradient(from: Hsla, to: Hsla) -> Background {
    linear_gradient(120.0, linear_color_stop(from, 0.0), linear_color_stop(to, 1.0))
}

fn paint(window: &mut Window, path: PathBuilder, color: impl Into<Background>) {
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl Plot<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.origin.x + px(x), self.origin.y + px(y))
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds {
            origin: self.at(x, y),
            size: size(px(w), px(h)),
        }
    }

    fn level(&self, values: &[f32], index: usize, count: usize) -> f32 {
        (band(values, index, count) * self.gain).min(1.0)
    }

    fn bars(&self, window: &mut Window, mirror: bool) {
        let step = self.w / self.count as f32;
        let width = step * 0.73;
        let cap = (step * 0.13).clamp(1.0, 4.0);
        let [gold, coral, blue] = self.colors;
        let baseline = if mirror { 0.5 } else { 0.92 } * self.h;
        let range = if mirror { 0.41 } else { 0.81 } * self.h;
        let rest = (self.h * 0.015).max(1.5);
        for i in 0..self.count {
            let x = (i as f32 + 0.135) * step;
            let height = rest + range * self.level(self.frame.bars(), i, self.count);
            let peak = rest + range * self.level(self.frame.peaks(), i, self.count);
            let tint = gold.blend(coral.opacity(i as f32 / self.count as f32));
            let body = self.rect(x, baseline - height, width, height);
            window.paint_quad(fill(body, gradient(tint, tint.opacity(0.55))));
            if mirror {
                let echo = self.rect(x, baseline + cap, width, height);
                window.paint_quad(fill(echo, gradient(blue.opacity(0.8), blue.opacity(0.16))));
            }
            if peak > rest {
                let marker = self.rect(x, baseline - peak - 2.0 * cap, width, cap);
                window.paint_quad(fill(marker, if mirror { gold } else { blue }));
            }
        }
    }

    fn dots(&self, window: &mut Window) {
        let count = self.count.min(56);
        let step = self.w / count as f32;
        let diameter = (0.65 * step).min(self.h * 0.1);
        for i in 0..count {
            let height = self.level(self.frame.bars(), i, count);
            let peak = self.level(self.frame.peaks(), i, count);
            let x = (i as f32 + 0.5) * step;
            let y = self.h * (0.8 - 0.62 * height);
            let d = diameter * (0.6 + height * 0.4);
            let tint = self.colors[0].blend(self.colors[1].opacity(height));
            for (cy, width, color) in [
                (y, d, tint),
                (self.h * (0.8 - 0.38 * height), d * 0.55, self.colors[1].opacity(0.48)),
                (self.h * (0.8 - 0.69 * peak), d * 0.42, self.colors[2]),
            ] {
                let r = width * 0.5;
                window.paint_quad(fill(self.rect(x - r, cy - r, width, width), color).corner_radii(px(r)));
            }
        }
    }

    fn radial(&self, window: &mut Window, burst: bool) {
        let side = self.w.min(self.h);
        let n = self.count.clamp(12, 96).min(((side * 0.55) as usize).max(12));
        let step = TAU / n as f32;
        let inner = side * 0.255;
        let ray = |index: f32, radius: f32| {
            let (sin, cos) = (index * step).sin_cos();
            self.at(self.w * 0.5 + radius * sin, self.h * 0.5 - radius * cos)
        };
        let height = |i| self.level(self.frame.bars(), i, n);
        let join = (height(0) + height(n - 1)) * 0.5;
        let mut body = PathBuilder::fill();
        let mut rim = PathBuilder::stroke(px((side * 0.003).max(1.0)));
        for i in 0..n {
            let k = i as f32;
            let blend = (i.min(n - 1 - i) as f32 / 3.0).min(1.0);
            let level = join + (height(i) - join) * blend;
            let r = inner + side * (0.028 + level * 0.18);
            if burst {
                body.move_to(ray(k - 0.34, inner));
                body.line_to(ray(k - 0.34, r));
                body.line_to(ray(k + 0.34, r));
                body.line_to(ray(k + 0.34, inner));
                body.close();
                let peak = self.level(self.frame.peaks(), i, n);
                let tip = (inner + side * (0.044 + peak * 0.18)).max(r + side * 0.012);
                rim.move_to(ray(k - 0.24, tip));
                rim.line_to(ray(k + 0.24, tip));
            } else {
                let p = ray(k, r);
                if i == 0 {
                    body.move_to(p);
                    rim.move_to(p);
                } else {
                    body.line_to(p);
                    rim.line_to(p);
                }
            }
        }
        if !burst {
            body.close();
            rim.close();
            body.move_to(ray(0.0, inner));
            for i in (1..n).rev() {
                body.line_to(ray(i as f32, inner));
            }
            body.close();
        }
        let [first, middle, last] = self.colors;
        paint(window, body, gradient(first, middle));
        paint(window, rim, last);
    }

    fn traces(&self, window: &mut Window, strings: bool) {
        let lines = if strings { 5 } else { 3 };
        let steps = (self.w as usize / 3).clamp(24, 127);
        for line in 0..lines {
            let amplitude = self.level(self.frame.bars(), line, lines);
            let thickness = (self.h * 0.004).clamp(1.0, 5.0);
            let mut path = PathBuilder::stroke(px(thickness));
            let mut previous = self.at(0.0, 0.0);
            for i in 0..=steps {
                let x = i as f32 / steps as f32;
                let taper = (PI * x).sin();
                let y = if strings {
                    let harmonic = ((line + 1) as f32 * PI * x).sin();
                    let base = 0.18 + line as f32 * 0.16;
                    base + harmonic * (0.012 + amplitude * 0.13) * taper
                } else {
                    let samples = self.frame.wave();
                    let index = i * (samples.len() - 1) / steps;
                    let signal = (samples[index] * self.gain).clamp(-1.0, 1.0);
                    let offset = line as f32 - 1.0;
                    0.5 + taper * (offset * 0.047 + signal * (0.34 + 0.06 * offset))
                };
                let p = self.at(x * self.w, y * self.h);
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.curve_to(point((previous.x + p.x) * 0.5, (previous.y + p.y) * 0.5), previous);
                }
                previous = p;
            }
            path.line_to(previous);
            let color = self.colors[line % 3];
            paint(window, path, gradient(color, self.colors[(line + 1) % 3]));
        }
    }

    // Small vector glyphs (. - + = #) in three paths. No text shaping, font fallback or per-cell elements.
    fn ascii(&self, window: &mut Window) {
        let n = self.count.min(36).min(((self.w / 7.0) as usize).max(1));
        let dx = self.w / n as f32;
        let rows = ((self.h / (dx * 1.25)) as usize).clamp(3, 12);
        let dy = self.h * 0.9 / rows as f32;
        let unit = dx.min(dy) * 0.118;
        let mut paths = self.colors.map(|_| PathBuilder::stroke(px((unit * 0.95).max(0.8))));
        for i in 0..n {
            let level = self.level(self.frame.bars(), i, n);
            let height = level * (rows - 1) as f32;
            for j in 0..=height.round() as usize {
                let x = (i as f32 + 0.5) * dx;
                let y = 0.95 * self.h - (j as f32 + 0.5) * dy;
                let path = &mut paths[(j * 3 / rows).min(2)];
                let mut stroke = |a: f32, b: f32, c: f32, d: f32| {
                    path.move_to(self.at(x + a * unit, y + b * unit));
                    path.line_to(self.at(x + c * unit, y + d * unit));
                };
                match ((height - j as f32 + 0.5) * 1.1) as usize {
                    0 => stroke(-0.65, 0.0, 0.65, 0.0),
                    1 => stroke(-2.5, 0.0, 2.5, 0.0),
                    2 => {
                        stroke(-2.5, 0.0, 2.5, 0.0);
                        stroke(0.0, -2.5, 0.0, 2.5);
                    }
                    density => {
                        for offset in [-1.2, 1.2] {
                            stroke(-2.8, offset, 2.8, offset);
                            if density > 3 {
                                stroke(offset + 0.5, -3.0, offset - 0.5, 3.0);
                            }
                        }
                    }
                }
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
