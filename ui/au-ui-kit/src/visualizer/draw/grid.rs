use gpui_kit::{Bounds, PathBuilder, Window, fill, point, px, size};

use super::super::curve::{glyph, smooth_open};
use super::super::signal::{COLUMNS, ROWS};
use super::{Plot, paint};

impl Plot<'_> {
    // Small vector glyphs (. - + = #) following the smoothed curve. No text shaping.
    pub(super) fn text_wave(&self, window: &mut Window) {
        let n = self.count.clamp(4, 96).min(((self.w / 9.0) as usize).max(4));
        let mut raw = [0.0_f32; 96];
        for (i, slot) in raw.iter_mut().take(n).enumerate() {
            *slot = self.smooth_column(self.frame.curve(), i, n);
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
    pub(super) fn ascii(&self, window: &mut Window) {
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

    pub(super) fn spectrogram(&self, window: &mut Window) {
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

    pub(super) fn matrix(&self, window: &mut Window) {
        let count = self.count.min(64).min(((self.w / 5.0) as usize).max(1));
        let dx = self.w / count as f32;
        let rows = ((self.h * 0.44 / dx) as usize).clamp(2, 16);
        let dy = (self.h * 0.90 / (2 * rows + 1) as f32).min(dx * 1.3);
        let diameter = dx.min(dy) * self.share(0.78);
        let [core, edge, idle] = self.colors;
        for i in 0..count {
            let x = (i as f32 + 0.5) * dx;
            let level = (self.column(self.frame.bars(), i, count) * self.length()).min(1.0);
            for j in 0..=rows {
                let t = j as f32 / rows as f32;
                let amount = ((level - t) * rows as f32 + 1.0).clamp(0.0, 1.0);
                let radius = diameter * (0.12 + amount * 0.38);
                let tint = if self.look.fade {
                    core.blend(edge.opacity(t))
                } else {
                    core
                };
                let fade = if self.look.fade { 1.0 - 0.65 * t } else { 1.0 };
                let color = idle.blend(tint.opacity(amount)).opacity(0.14 + amount * 0.86 * fade);
                let offset = j as f32 * dy;
                for y in [self.h * 0.5 - offset, self.h * 0.5 + offset]
                    .into_iter()
                    .take(if j == 0 { 1 } else { 2 })
                {
                    // The matrix is intrinsically mirrored. Ignore a flip left
                    // over from another style, including subpixel rounding.
                    let cell = Bounds {
                        origin: self.origin + point(px(x - radius), px(y - radius)),
                        size: size(px(radius * 2.0), px(radius * 2.0)),
                    };
                    window.paint_quad(fill(cell, color).corner_radii(px(radius)));
                }
            }
        }
    }

    pub(super) fn led(&self, window: &mut Window) {
        let count = self.count.min(48).min(((self.w / 6.0) as usize).max(1));
        let dx = self.w / count as f32;
        let rows = ((self.h / (dx * 0.42).max(4.0)) as usize).clamp(4, 30);
        let dy = self.h * 0.92 / rows as f32;
        let width = dx * self.share(0.82);
        let [low, high, peak] = self.colors;
        for i in 0..count {
            let x = (i as f32 + 0.5) * dx - width * 0.5;
            let height = |values: &[f32]| {
                let level = (self.column(values, i, count) * self.length()).min(1.0);
                level * (rows - 1) as f32
            };
            let lit = height(self.frame.bars());
            let marker = (height(self.frame.peaks()).ceil() as usize + 1).min(rows - 1);
            for j in 0..rows {
                let y = self.h * 0.96 - (j as f32 + 0.5) * dy;
                let (color, h) = if self.look.tips && j == marker {
                    (peak, dy * (0.54 * self.tip_size()).min(0.96))
                } else {
                    let t = j as f32 / (rows - 1) as f32;
                    let tint = if self.look.fade {
                        low.blend(high.opacity(t))
                    } else {
                        low
                    };
                    let intensity = (lit + 1.0 - j as f32).clamp(0.0, 1.0);
                    let fade = if self.look.fade { 1.0 - 0.65 * t } else { 1.0 };
                    (tint.opacity(0.10 + 0.90 * intensity * fade), dy * 0.70)
                };
                let cell = self.rect(x, y - h * 0.5, width, h);
                window.paint_quad(fill(cell, color).corner_radii(px(h.min(width) * 0.25)));
            }
        }
    }

    // A monospaced trace made of -, /, \ and |. Keep the marks separate
    // even on steep transitions, without shaping text on the render thread.
    pub(super) fn ascii_line(&self, window: &mut Window) {
        let count = self.count.max(4).min(((self.w / 7.0) as usize).max(4));
        let dx = self.w / count as f32;
        let rows = ((self.h * 0.75 / dx) as usize).clamp(3, 36);
        let dy = self.h * 0.75 / rows as f32;
        let mut values = [0.0; 128];
        for (i, level) in values[..count].iter_mut().enumerate() {
            *level = self.smooth_column(self.frame.curve(), i, count);
        }
        let mut levels = [0.0; 128];
        smooth_open(&values, count, &mut levels);
        let mut marks = PathBuilder::stroke(self.stroke((dx.min(dy) * 0.10).clamp(1.0, 2.4)));
        let row = |v: f32| ((v * self.length()).min(1.0) * rows as f32).round();
        let mut last = row(levels[0]);
        for (i, &level) in levels[..count].iter().enumerate() {
            let x = (i as f32 + 0.5) * dx;
            let next = row(level);
            let delta = next - last;
            let y = |r: f32| self.h * 0.87 - r * dy;
            let steps = (delta.abs() as usize).max(1);
            for step in 0..steps {
                let a = step as f32 / steps as f32;
                let b = (step + 1) as f32 / steps as f32;
                let left = if step == 0 { x - dx * 0.41 } else { x };
                let right = if step + 1 == steps { x + dx * 0.41 } else { x };
                let inset = delta.clamp(-1.0, 1.0) * 0.08;
                marks.move_to(self.at(left, y(last + a * delta + inset)));
                marks.line_to(self.at(right, y(last + b * delta - inset)));
            }
            last = next;
        }
        paint(window, marks, super::gradient(self.colors[0], self.colors[2]));
    }
}
