use std::f32::consts::TAU;

use gpui_kit::{PathBuilder, Window, point, px};

use super::super::curve::{smooth_closed, trace_closed};
use super::{Plot, paint};

impl Plot<'_> {
    /// The radius of the hole, and how long a ray may be of what it is by itself, so that it stays inside.
    fn hole(&self, side: f32) -> (f32, f32) {
        let hole = f32::from(self.look.hole) / 100.0;
        let widest = side * 0.27 * hole;
        let wanted = side * (0.042 + 0.19 * self.length());
        let fits = ((side * 0.498 - widest) / wanted).min(1.0);
        (side * (0.24 + self.frame.bass() * 0.03) * hole, fits)
    }

    pub(super) fn ring(&self, window: &mut Window) {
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
            let level = self.smooth_level(self.frame.curve(), mirrored, half);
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

    pub(super) fn burst(&self, window: &mut Window) {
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

    // Use a single stroke so every spoke stays the same width from root to tip.
    pub(super) fn spokes(&self, window: &mut Window) {
        let side = self.w.min(self.h);
        let (inner, fits) = self.hole(side);
        let n = self.count.clamp(12, 128).min((inner * 2.8) as usize + 12) & !1;
        let step = TAU / n as f32;
        let width = (inner * step * self.share(0.48)).max(0.65);
        let mut rays = PathBuilder::stroke(px(width));
        for i in 0..n {
            let (sin, cos) = ((i as f32 + 0.5) * step + self.spin).sin_cos();
            let at = |r| self.at(self.w * 0.5 + sin * r, self.h * 0.5 - cos * r);
            let band = i.min(n - 1 - i);
            let level = self.level(self.frame.bars(), band, n / 2);
            let reach = side * fits * (0.016 + 0.19 * self.length() * level.sqrt());
            rays.move_to(at(inner));
            rays.line_to(at(inner + reach));
        }
        paint(window, rays, self.body(self.colors[0], self.colors[2]));
    }

    pub(super) fn halo(&self, window: &mut Window) {
        let side = self.w.min(self.h);
        let (inner, fits) = self.hole(side);
        let n = self.count.clamp(16, 96) & !1;
        let step = TAU / n as f32;
        let mut bands = [0.0; 96];
        for (i, level) in bands[..n].iter_mut().enumerate() {
            *level = self.smooth_level(self.frame.curve(), i.min(n - 1 - i), n / 2).sqrt();
        }
        let mut smooth = [0.0; 96];
        smooth_closed(&bands, n, &mut smooth);
        let mut outside = [point(px(0.0), px(0.0)); 96];
        let mut inside = outside;
        let thickness = self.share(0.62);
        // Neighbouring bands give each ribbon its own profile. Sample both
        // directions so the seam closes and the two sides remain balanced.
        for layer in (0..3).rev() {
            let offset = layer * (n / 16);
            for i in 0..n {
                let (sin, cos) = ((i as f32 + 0.5) * step + self.spin).sin_cos();
                let at = |r| self.at(self.w * 0.5 + sin * r, self.h * 0.5 - cos * r);
                let level = (smooth[(i + offset) % n] + smooth[(i + n - offset) % n]) * 0.5;
                let lift = self.length() * (0.058 + 0.025 * layer as f32) * level;
                let base = side * fits * (0.008 * layer as f32 + lift);
                let width = side * fits * thickness * (0.022 + 0.026 * level);
                inside[i] = at(inner + base);
                outside[i] = at(inner + base + width);
            }
            let mut ribbon = PathBuilder::fill();
            trace_closed(&mut ribbon, &outside[..n], false);
            trace_closed(&mut ribbon, &inside[..n], true);
            let from = self.colors[layer].opacity(0.95);
            let to = self.colors[(layer + 1) % 3].opacity(0.68);
            paint(window, ribbon, self.body(from, to));
        }
    }
}
