//! Find the closest point in the free space of the canvas. No history from a previous mouse move.
use au_contracts::home::{Layout, LayoutKind, Rect, Size, TileMove};

use au_contracts::widget::WidgetInfo;
use au_home::edit::place_free;

pub(super) fn canvas(kind: LayoutKind) -> (f32, f32) {
    if kind == LayoutKind::Portrait {
        (90., 160.)
    } else {
        (160., 90.)
    }
}

fn overlap(a: Rect, b: Rect) -> f32 {
    let width = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let height = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    width.max(0.) * height.max(0.)
}

/// The closest free rectangle either keeps its coordinate or touches a boundary on each axis.
pub(super) fn nearest(kind: LayoutKind, r: Rect, occupied: &[Rect]) -> Option<Rect> {
    let (w, h) = canvas(kind);
    let mut xs = vec![r.x, 0., w - r.w];
    let mut ys = vec![r.y, 0., h - r.h];
    for b in occupied {
        xs.extend([b.x - r.w, b.x + b.w]);
        ys.extend([b.y - r.h, b.y + b.h]);
    }
    let mut answer = None;
    let mut best = f32::INFINITY;
    for x in xs {
        let dx = (x - r.x).powi(2);
        if x < 0. || x + r.w > w || dx >= best {
            continue;
        }
        for &y in &ys {
            let d = dx + (y - r.y).powi(2);
            if y < 0. || y + r.h > h || d >= best {
                continue;
            }
            let at = Rect { x, y, ..r };
            if !occupied.iter().any(|b| overlap(*b, at) > 0.001) {
                answer = Some(at);
                best = d;
            }
        }
    }
    answer
}

/// Returns just the neighbours to move, in paint order. Existing stacks, pins on locked tiles
/// and hidden tiles never get pulled apart by a passing tile.
pub fn make_room(layout: &Layout, kind: LayoutKind, moving: &[TileMove]) -> Vec<TileMove> {
    let visible: Vec<_> = layout.tiles.iter().filter(|t| !t.hidden).collect();
    let mut occupied: Vec<_> = visible
        .iter()
        .map(|t| moving.iter().find(|m| m.id == t.id).map_or(t.rect, |m| m.rect))
        .collect();
    let mut displaced = Vec::new();
    for (i, t) in visible.iter().enumerate() {
        if t.locked
            || moving.iter().any(|m| m.id == t.id)
            || !moving
                .iter()
                .any(|m| 3. * overlap(m.rect, t.rect) > t.rect.w * t.rect.h)
            || visible.iter().any(|b| b.id != t.id && overlap(t.rect, b.rect) > 0.)
        {
            continue;
        }
        let original = occupied.remove(i);
        let next = nearest(kind, original, &occupied).unwrap_or(original);
        occupied.insert(i, next);
        if next != original {
            displaced.push(TileMove {
                id: t.id.clone(),
                rect: next,
            });
        }
    }
    displaced
}

pub(super) fn default_rect(i: &WidgetInfo, kind: LayoutKind) -> Rect {
    let (w, h) = canvas(kind);
    Rect {
        x: 0.,
        y: 0.,
        w: i.default.w.clamp(6., w),
        h: i.default.h.clamp(5., h),
    }
}

pub(super) fn unique_id(layout: &Layout, widget: &str) -> String {
    let mut n = 1;
    while layout.tiles.iter().any(|t| t.id == format!("{widget}-{n}")) {
        n += 1;
    }
    format!("{widget}-{n}")
}

pub(super) fn free(layout: &Layout, kind: LayoutKind, r: Rect) -> Rect {
    let p = place_free(layout, Size { w: r.w, h: r.h });
    let (w, h) = canvas(kind);
    let wanted = Rect {
        x: p.x.min(w - r.w),
        y: p.y.min(h - r.h),
        ..r
    };
    let occupied: Vec<_> = layout.tiles.iter().map(|t| t.rect).collect();
    nearest(kind, wanted, &occupied).unwrap_or(wanted)
}
