//! Seed the other orientation without changing stacking, identity or widget configuration.
use au_contracts::home::{Layout, LayoutKind, Rect};

use super::room::{canvas, nearest};

pub fn fit(source: &Layout, target: LayoutKind) -> Layout {
    let (w, h) = canvas(target);
    let mut result = source.clone();
    let mut taken = Vec::new();
    for tile in &mut result.tiles {
        let r = tile.rect;
        let scale = 1_f32.min(w / r.w).min(h / r.h);
        let width = (r.w * scale).clamp(6., w);
        let height = (r.h * scale).clamp(5., h);
        // Preserve relative centres, then make room locally when the short axis is crowded.
        let desired = Rect {
            x: ((r.x + r.w / 2.) * w / h - width / 2.).clamp(0., w - width),
            y: ((r.y + r.h / 2.) * h / w - height / 2.).clamp(0., h - height),
            w: width,
            h: height,
        };
        tile.rect = desired;
        if !tile.hidden {
            tile.rect = nearest(target, desired, &taken).unwrap_or(desired);
            taken.push(tile.rect);
        }
    }
    result
}
