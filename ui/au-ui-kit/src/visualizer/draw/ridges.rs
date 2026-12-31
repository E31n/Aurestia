//! Adapted from sympHH's ridge profile and line occlusion. See NOTICE.md.
use std::f32::consts::PI;

use gpui_kit::{PathBuilder, Window};

use super::super::signal::{COLUMNS, ROWS};
use super::{Plot, paint};

const POINTS: usize = 121;

/// Alternate the spectrum bins either side of the centre, with bass in the
/// middle. The small variations travel with their ridge instead of flickering.
fn hill(levels: &[f32; ROWS], number: usize, i: usize) -> f32 {
    let x = i as f32 * 2.0 / (POINTS - 1) as f32 - 1.0;
    let distance = x.abs() / 0.56;
    if distance >= 1.0 {
        return 0.0;
    }
    let at = distance * (ROWS / 2) as f32;
    let bin = 2 * at as usize + usize::from(x > 0.0);
    let level = levels[bin];
    let next = levels.get(bin + 2).copied().unwrap_or(0.0);
    let value = level + (next - level) * at.fract();
    let taper = 0.5 + 0.5 * (PI * distance).cos();
    let mut seed = (number as u32).wrapping_mul(0x9e37_79b9) ^ (i as u32).wrapping_mul(0x85eb_ca6b);
    seed = (seed ^ (seed >> 15)).wrapping_mul(0x2c1b_3c6d);
    let rough = (seed & 0xffff) as f32 / 65535.0;
    value.powf(1.25) * (0.35 + 0.65 * taper) * taper.powf(0.35) * (0.82 + 0.36 * rough)
}

impl Plot<'_> {
    pub(super) fn ridges(&self, window: &mut Window) {
        let lines = ((self.h / 6.0) as usize).clamp(4, 38);
        let stroke = self.stroke((self.h * 0.0032).clamp(1.1, 4.0));
        let width = (self.w * 0.94).min(self.h * 1.7);
        let left = (self.w - width) * 0.5;
        let dx = width / (POINTS - 1) as f32;
        let tall = (lines as f32 * 0.32).min(8.0) * self.length();
        let gap = (self.h - 2.0 * stroke.as_f32()).max(0.0) / (lines as f32 + tall * 1.18);
        let (serial, part) = self.frame.ridge_time();
        let mut horizon = [self.h; POINTS];
        let mut levels = [0.0; ROWS];

        // The closest line follows the live envelope. Every other line keeps
        // its identity as it travels towards the back of the stage.
        for age in 0..=lines {
            let back = if age == 0 { 0.0 } else { (age - 1) as f32 + part };
            let depth = back / lines as f32;
            let base = self.h - stroke.as_f32() - gap * back;
            if age == 0 {
                for (i, value) in levels.iter_mut().enumerate() {
                    *value = self.smooth_level(self.frame.curve(), i, ROWS);
                }
            } else {
                let column = self.frame.column(COLUMNS - age);
                for (value, level) in levels.iter_mut().zip(column) {
                    *value = (level * self.gain * self.frame.history_gain).min(1.0);
                }
            }
            let number = serial.wrapping_add(1).wrapping_sub(age);
            let mut path = PathBuilder::stroke(stroke);
            let mut previous = 0.0;
            let mut clearance = 0.0;
            let mut visible = false;
            // Clip segments at their intersection with a nearer line. The
            // background of the player or widget shows through the gaps.
            for (i, ceiling) in horizon.iter_mut().enumerate() {
                let y = base - hill(&levels, number, i) * tall * gap;
                let x = left + i as f32 * dx;
                let above = *ceiling - y;
                if i > 0 && (above > 0.0) != (clearance > 0.0) {
                    let t = clearance / (clearance - above);
                    let edge = self.at(x - (1.0 - t) * dx, previous + (y - previous) * t);
                    if above > 0.0 {
                        path.move_to(edge);
                    } else {
                        path.line_to(edge);
                    }
                }
                if above > 0.0 {
                    let point = self.at(x, y);
                    if i == 0 {
                        path.move_to(point);
                    } else {
                        path.line_to(point);
                    }
                    visible = true;
                    *ceiling = y;
                }
                previous = y;
                clearance = above;
            }
            if visible {
                let alpha = if self.look.fade { 1.0 - 0.6 * depth } else { 1.0 };
                let fade_out = ((1.0 - depth) * 8.0).clamp(0.0, 1.0);
                paint(window, path, self.tint(1.0 - depth).opacity(alpha * fade_out));
            }
        }
    }
}
