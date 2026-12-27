//! Allocation-free smoothing, curve tracing and vector glyph helpers for visualiser styles.

use gpui_kit::{PathBuilder, Pixels, Point, point};

/// Smooth neighbours with a 25 / 50 / 25 kernel. Endpoints clamp to themselves.
pub(super) fn smooth_open(src: &[f32], count: usize, out: &mut [f32]) {
    let n = count.min(out.len()).min(src.len());
    for i in 0..n {
        let prev = src[i.saturating_sub(1)];
        let curr = src[i];
        let next = src[(i + 1).min(n - 1)];
        out[i] = prev * 0.25 + curr * 0.5 + next * 0.25;
    }
}

/// Smooth neighbours with circular wrap so a closed ring has no seam.
pub(super) fn smooth_closed(src: &[f32], count: usize, out: &mut [f32]) {
    let n = count.min(out.len()).min(src.len());
    if n == 0 {
        return;
    }
    for i in 0..n {
        let prev = src[(i + n - 1) % n];
        let curr = src[i];
        let next = src[(i + 1) % n];
        out[i] = prev * 0.25 + curr * 0.5 + next * 0.25;
    }
}

/// Trace a smooth open quadratic curve through `points`.
pub(super) fn trace_open(path: &mut PathBuilder, points: &[Point<Pixels>], move_start: bool) {
    let Some(&first) = points.first() else {
        return;
    };
    if move_start {
        path.move_to(first);
    } else {
        path.line_to(first);
    }
    let mut prev = first;
    for &p in &points[1..] {
        path.curve_to(midpoint(prev, p), prev);
        prev = p;
    }
    path.line_to(prev);
}

/// Uniform horizontal spacing lets us interpolate the actual band heights without resampling.
/// A flat tangent at each extremum keeps a loud neighbour from pulling a trough below the floor.
pub(super) fn trace_spectrum(path: &mut PathBuilder, points: &[Point<Pixels>], area: bool) {
    let Some(&first) = points.first() else { return };
    if area {
        path.line_to(first);
    } else {
        path.move_to(first);
    }
    let mut slope = 0.0;
    for (i, pair) in points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        let dx = (b.x - a.x) / 3.0;
        let rise = (b.y - a.y).as_f32();
        let next = points.get(i + 2).map_or(0.0, |c| (c.y - b.y).as_f32());
        let end = if rise * next > 0.0 {
            2.0 * rise * next / (rise + next)
        } else {
            0.0
        };
        path.cubic_bezier_to(
            b,
            point(a.x + dx, a.y + gpui_kit::px(slope / 3.0)),
            point(b.x - dx, b.y - gpui_kit::px(end / 3.0)),
        );
        slope = end;
    }
}

/// Trace a C1-continuous closed quadratic curve through `points`, in forward or reverse order.
pub(super) fn trace_closed(path: &mut PathBuilder, points: &[Point<Pixels>], reverse: bool) {
    let n = points.len();
    if n < 3 {
        return;
    }
    let at = |i: usize| if reverse { points[n - 1 - i] } else { points[i] };
    path.move_to(midpoint(at(n - 1), at(0)));
    for i in 0..n {
        let ctrl = at(i);
        let next = at((i + 1) % n);
        path.curve_to(midpoint(ctrl, next), ctrl);
    }
    path.close();
}

/// Append a small vector glyph (`.` `-` `+` `=` `#`) centred at `(x, y)` without text shaping.
pub(super) fn glyph(
    path: &mut PathBuilder,
    at: impl Fn(f32, f32) -> Point<Pixels>,
    x: f32,
    y: f32,
    unit: f32,
    density: usize,
) {
    let mut stroke = |a: f32, b: f32, c: f32, d: f32| {
        path.move_to(at(x + a * unit, y + b * unit));
        path.line_to(at(x + c * unit, y + d * unit));
    };
    match density {
        0 => stroke(-0.65, 0.0, 0.65, 0.0),
        1 => stroke(-2.5, 0.0, 2.5, 0.0),
        2 => {
            stroke(-2.5, 0.0, 2.5, 0.0);
            stroke(0.0, -2.5, 0.0, 2.5);
        }
        _ => {
            for offset in [-1.2, 1.2] {
                stroke(-2.8, offset, 2.8, offset);
                if density > 3 {
                    stroke(offset + 0.5, -3.0, offset - 0.5, 3.0);
                }
            }
        }
    }
}

fn midpoint(a: Point<Pixels>, b: Point<Pixels>) -> Point<Pixels> {
    point((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}
