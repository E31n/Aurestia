//! A gutter is useful only alongside another tile. Retain normal alignment on the other axis.
use au_contracts::home::{Layout, Rect};
use au_home::edit::{Guide, snap};

const GAP: f32 = 1.6;

fn across(r: Rect) -> Rect {
    Rect {
        x: r.y,
        y: r.x,
        w: r.h,
        h: r.w,
    }
}

fn gutter(r: Rect, neighbour: Rect) -> Option<Rect> {
    let y = r.y.max(neighbour.y);
    let h = (r.y + r.h).min(neighbour.y + neighbour.h) - y;
    if h <= 0. {
        return None;
    }
    let x = if (r.x - neighbour.x - neighbour.w - GAP).abs() < 0.001 {
        neighbour.x + neighbour.w
    } else if (neighbour.x - r.x - r.w - GAP).abs() < 0.001 {
        r.x + r.w
    } else {
        return None;
    };
    Some(Rect { x, y, w: GAP, h })
}

fn beside(raw: f32, r: Rect, others: impl Iterator<Item = Rect>) -> Option<(f32, Rect)> {
    others
        .flat_map(|n| [(n.x + n.w + GAP, n), (n.x - r.w - GAP, n)])
        .filter(|(x, _)| (x - raw).abs() <= 1.)
        .filter(|(x, n)| gutter(Rect { x: *x, ..r }, *n).is_some())
        .min_by(|(a, _), (b, _)| (a - raw).abs().total_cmp(&(b - raw).abs()))
}

/// Returns the destination, remaining alignment guides and the filled gaps in canvas units.
pub fn snap_with_spacing(layout: &Layout, ids: &[&str], raw: Rect, free: bool) -> (Rect, Vec<Guide>, Vec<Rect>) {
    let (mut r, mut guides) = snap(layout, ids, raw, free);
    let mut gaps = Vec::new();
    if !free {
        let others = layout
            .tiles
            .iter()
            .filter(|t| !t.hidden && !ids.contains(&t.id.as_str()))
            .map(|t| t.rect);
        let horizontal = beside(raw.x, r, others.clone());
        if let Some((x, _)) = horizontal {
            r.x = x;
            guides.retain(|g| !matches!(g, Guide::Vertical(_)));
        }
        if let Some((y, n)) = beside(raw.y, across(r), others.map(across)) {
            r.y = y;
            guides.retain(|g| !matches!(g, Guide::Horizontal(_)));
            gaps.extend(gutter(across(r), n).map(across));
        }
        if let Some((_, n)) = horizontal {
            gaps.extend(gutter(r, n));
        }
    }
    (r, guides, gaps)
}
