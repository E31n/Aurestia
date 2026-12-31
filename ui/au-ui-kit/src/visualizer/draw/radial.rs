use std::f32::consts::TAU;

use gpui_kit::{LineCap, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window, point, px};

use super::super::curve::{smooth_closed, trace_closed};
use super::super::signal::HALO_LAYERS;
use super::{Plot, paint};

// Adapted from sympHH's closed spectrum curves and layered Halo. See NOTICE.md.
const BANDS: usize = 128;
const DETAIL: usize = 3;
const POINTS: usize = BANDS * DETAIL;

/// Mirror about the vertical axis, then interpolate the levels before converting
/// to polar coordinates. Smoothing the final x/y positions shrinks the hole.
fn contour(bands: &[f32], soft: usize, out: &mut [f32; POINTS]) {
    let n = bands.len();
    let mut blended = [0.0; BANDS];
    for (i, dst) in blended[..n].iter_mut().enumerate() {
        *dst = (0..=2 * soft).map(|k| bands[(i + n + k - soft) % n]).sum::<f32>() / (2 * soft + 1) as f32;
    }
    let mut smooth = [0.0; BANDS];
    smooth_closed(&blended, n, &mut smooth);
    for i in 0..n {
        let a = smooth[(i + n - 1) % n];
        let b = smooth[i];
        let c = smooth[(i + 1) % n];
        let d = smooth[(i + 2) % n];
        for step in 0..DETAIL {
            let t = step as f32 / DETAIL as f32;
            let value = b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
            out[i * DETAIL + step] = value.clamp(0.0, 1.0);
        }
    }
}

impl Plot<'_> {
    // Fade along each ray, not across the bounding box of the entire disc.
    // The alpha falloff remains visible when both stops use the same hue.
    fn ray_fill(&self, radians: f32, end: usize) -> gpui_kit::Background {
        let angle = if self.look.flip {
            180. - radians.to_degrees()
        } else {
            radians.to_degrees()
        };
        gpui_kit::linear_gradient(
            angle.rem_euclid(360.),
            gpui_kit::linear_color_stop(self.colors[0], 0.),
            gpui_kit::linear_color_stop(self.colors[end].opacity(0.18), 1.),
        )
        .into()
    }

    /// The radius of the hole, and how long a ray may be of what it is by itself, so that it stays inside.
    fn hole(&self, side: f32) -> (f32, f32) {
        let hole = f32::from(self.look.hole) / 100.0;
        let widest = side * 0.27 * hole;
        let wanted = side * (0.042 + 0.19 * self.length());
        let fits = ((side * 0.498 - widest) / wanted).min(1.0);
        (side * super::Kind::Ring.art_radius(hole, self.frame.art_bass), fits)
    }

    fn rays(&self, n: usize) -> [(f32, f32); POINTS] {
        let mut rays = [(0.0, 0.0); POINTS];
        let step = TAU / (n * DETAIL) as f32;
        // The seam falls midway between the last and first bass samples.
        for (i, ray) in rays[..n * DETAIL].iter_mut().enumerate() {
            *ray = ((i as f32 + DETAIL as f32 * 0.5) * step + self.spin).sin_cos();
        }
        rays
    }

    fn radial_point(&self, (sin, cos): (f32, f32), radius: f32) -> Point<Pixels> {
        self.at(self.w * 0.5 + radius * sin, self.h * 0.5 - radius * cos)
    }

    fn profile(&self, levels: &[f32], n: usize, soft: usize) -> [f32; POINTS] {
        let mut bands = [0.0; BANDS];
        for i in 0..n / 2 {
            bands[i] = self.smooth_level(levels, i, n / 2);
            bands[n - 1 - i] = bands[i];
        }
        let mut out = [0.0; POINTS];
        contour(&bands[..n], soft, &mut out);
        out
    }

    pub(super) fn ring(&self, window: &mut Window) {
        let side = self.w.min(self.h);
        let n = self.count.clamp(16, BANDS).min(((side * 0.55) as usize).max(16)) & !1;
        let rays = self.rays(n);
        let levels = self.profile(&self.frame.radial, n, 0);
        let (inner, _) = self.hole(side);
        let room = side * 0.5 - inner;
        let width = self.stroke((side * 0.004).clamp(1.1, 3.5)).as_f32().min(room * 0.32);
        let tip = (width * self.tip_size()).min(room * 0.42);
        let gap = (side * 0.013).clamp(1.0, 8.0).max(tip * 0.55).min(room * 0.3);
        let reach = (room - gap - 0.6 * width.max(tip) - 0.5).max(0.0);
        let mut outer = [point(px(0.0), px(0.0)); POINTS];
        let mut echo = outer;
        let mut hole = outer;
        let count = n * DETAIL;
        for i in 0..count {
            let rise = reach * (levels[i].powf(0.7) * self.length()).min(1.0);
            outer[i] = self.radial_point(rays[i], inner + gap + rise);
            echo[i] = self.radial_point(rays[i], inner + gap + rise * 0.55);
            hole[i] = self.radial_point(rays[i], inner);
        }

        let [first, middle, last] = self.colors;
        let mut body = PathBuilder::fill();
        trace_closed(&mut body, &outer[..count], false);
        trace_closed(&mut body, &hole[..count], true);
        paint(window, body, self.body(first.opacity(0.20), middle.opacity(0.13)));
        if self.look.echo {
            let mut inner_echo = PathBuilder::stroke(px(width * 0.68));
            trace_closed(&mut inner_echo, &echo[..count], false);
            paint(window, inner_echo, self.body(last.opacity(0.46), middle.opacity(0.54)));
        }
        if self.look.tips {
            let mut rim = PathBuilder::stroke(px(tip));
            trace_closed(&mut rim, &outer[..count], false);
            paint(window, rim, self.body(first, last));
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
            if self.look.fade {
                let blade = std::mem::replace(&mut body, PathBuilder::fill());
                paint(window, blade, self.ray_fill((k + 0.5) * step + self.spin, 1));
            }
            let tip = (inner + side * fits * (0.042 + peak * reach)).max(r + side * 0.012);
            rim.move_to(ray(k - wide * 0.7, tip));
            rim.line_to(ray(k + wide * 0.7, tip));
        }

        let [first, _, last] = self.colors;
        if !self.look.fade {
            paint(window, body, first);
        }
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

    pub(super) fn spokes(&self, window: &mut Window) {
        let side = self.w.min(self.h);
        let (inner, _) = self.hole(side);
        let room = side * 0.5 - inner;
        let n = self.count.clamp(12, BANDS).min(((inner * 1.6) as usize).max(12)) & !1;
        let levels = self.profile(&self.frame.radial, n, 0);
        let pitch = TAU * inner / (n * DETAIL / 2) as f32;
        let width = (pitch * self.share(0.52)).clamp(0.65, 6.0).min(room * 0.25);
        let base = inner + width * 0.5 + (side * 0.012).min(8.0);
        let reach = (side * 0.5 - base - width * 0.6 - 0.5).max(0.0);
        let stroke = || {
            PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: width,
                line_cap: LineCap::Round,
                ..Default::default()
            }))
        };
        let mut spokes = stroke();
        for i in (0..n * DETAIL).step_by(2) {
            let level = (levels[i] + levels[(i + n * DETAIL - 1) % (n * DETAIL)]) * 0.5;
            let rise = (0.045 + 0.955 * self.length() * level.powf(0.7)).min(1.0);
            // Half a sample left puts the seam between two rounded spokes.
            let angle = TAU * (i + 1) as f32 / (n * DETAIL) as f32 + self.spin;
            let ray = angle.sin_cos();
            spokes.move_to(self.radial_point(ray, base));
            spokes.line_to(self.radial_point(ray, base + reach * rise));
            if self.look.fade {
                let spoke = std::mem::replace(&mut spokes, stroke());
                paint(window, spoke, self.ray_fill(angle, 2));
            }
        }
        if !self.look.fade {
            paint(window, spokes, self.colors[0]);
        }
    }

    pub(super) fn halo(&self, window: &mut Window) {
        const SOFT: [usize; HALO_LAYERS] = [1, 2, 2, 3, 4, 5];
        let side = self.w.min(self.h);
        let inner = side * super::Kind::Halo.art_radius(f32::from(self.look.hole) / 100.0, self.frame.art_bass);
        let n = self.count.clamp(16, BANDS).min(((side * 0.55) as usize).max(16)) & !1;
        let count = n * DETAIL;
        let rays = self.rays(n);
        let room = (side * 0.5 - inner - 0.5).max(0.0);
        let rim = (inner * 0.035).max(1.0).min(room * 0.20);
        let mut outside = [point(px(0.0), px(0.0)); POINTS];
        // A gradient already separates adjacent layers. Keep the pale tones of
        // the cover visible even over a dark backdrop.
        let single = self.colors[0] == self.colors[1] && self.colors[1] == self.colors[2];
        let fade = if single { 0.60 } else { 0.10 };
        // Paint complete silhouettes under the album, oldest first. The edge
        // of a quieter layer may disappear behind a stronger, newer one.
        for layer in (0..HALO_LAYERS).rev() {
            let levels = self.profile(&self.frame.halo_layer(layer), n, SOFT[layer]);
            let k = layer as f32;
            let separation = 0.056 * self.share(0.625) * k;
            for i in 0..count {
                let lift = (0.62 + 0.075 * k) * levels[i].powf(1.1) * self.length();
                let radius = inner + rim + (room - rim) * (separation + lift).min(1.0);
                outside[i] = self.radial_point(rays[i], radius);
            }
            let mut shape = PathBuilder::fill();
            trace_closed(&mut shape, &outside[..count], false);
            let depth = k / HALO_LAYERS as f32;
            let ink = if layer == 0 { self.front } else { self.tint(depth) };
            let alpha = if self.look.fade { 1.0 - fade * depth } else { 1.0 };
            paint(window, shape, ink.opacity(alpha));
        }
    }
}
