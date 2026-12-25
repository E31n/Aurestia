//! Pack the controls into the free space beside the selection.
use au_ui_kit::t;
use gpui_kit::{Pixels, point, px, size};

use super::{Action, BoxPx, Cluster, draw::Pill};

const HEIGHT: f32 = 34.;
const GAP: f32 = 8.;
/// Around all of them.
const PLATE: f32 = 10.;
const PITCH: f32 = HEIGHT + GAP;

#[derive(Clone, Copy)]
enum Side {
    Above,
    Below,
    Left,
    Right,
}

struct Place {
    side: Side,
    anchor: BoxPx,
    width: Pixels,
    rows: usize,
    count: usize,
}

fn pack(pills: &[Pill], width: Pixels, rows: usize) -> Vec<BoxPx> {
    let mut x = px(0.);
    let mut row = 0;
    let mut boxes = Vec::new();
    for pill in pills {
        let w = pill.width().min(width);
        if x > px(0.) && (pill.new_row || x + w > width) {
            x = px(0.);
            row += 1;
        }
        if row >= rows {
            break;
        }
        boxes.push(BoxPx {
            origin: point(x, px(row as f32 * PITCH)),
            size: size(w, px(HEIGHT)),
        });
        x += w + px(GAP);
    }
    boxes
}

impl Place {
    fn offset(&self, boxes: &[BoxPx], view: BoxPx) -> gpui_kit::Point<Pixels> {
        let w = boxes.iter().map(|b| b.right()).max().unwrap_or_default();
        let h = boxes.last().map(|b| b.bottom()).unwrap_or_default();
        let a = self.anchor;
        let x = match self.side {
            Side::Left => a.origin.x - w - px(GAP),
            Side::Right => a.right() + px(GAP),
            _ => a.origin.x,
        };
        let y = match self.side {
            Side::Above => a.origin.y - h - px(26.),
            Side::Below => a.bottom() + px(26.),
            _ => a.origin.y,
        };
        point(
            x.max(view.origin.x).min(view.right() - w),
            y.max(view.origin.y).min(view.bottom() - h),
        )
    }

    fn find(view: BoxPx, tiles: &[BoxPx], pills: &[Pill]) -> Option<Self> {
        let group = tiles.iter().copied().reduce(|a, b| a.union(&b))?;
        let mut best: Option<Self> = None;
        for a in std::iter::once(group).chain(tiles.iter().copied()) {
            let w = view.size.width;
            let h = view.size.height;
            for (side, width, height) in [
                (Side::Right, view.right() - a.right() - px(GAP), h),
                (Side::Left, a.origin.x - view.origin.x - px(GAP), h),
                (Side::Below, w, view.bottom() - a.bottom() - px(GAP)),
                (Side::Above, w, a.origin.y - view.origin.y - px(GAP)),
            ] {
                let width = width.min(px(420.));
                let rows = ((height.as_f32() + GAP) / PITCH).min(6.) as usize;
                if width < px(80.) || rows == 0 {
                    continue;
                }
                let boxes = pack(pills, width, rows);
                let place = Self {
                    side,
                    anchor: a,
                    width,
                    rows,
                    count: boxes.len(),
                };
                let offset = place.offset(&boxes, view);
                let mut rect = BoxPx {
                    origin: offset,
                    size: size(width, px(HEIGHT)),
                };
                rect.size.width = boxes.iter().map(|b| b.right()).max().unwrap_or_default();
                rect.size.height = boxes.last().map(|b| b.bottom()).unwrap_or_default();
                if tiles.iter().any(|tile| rect.intersects(tile)) {
                    continue;
                }
                if best
                    .as_ref()
                    .is_none_or(|old| (place.count, width) > (old.count, old.width))
                {
                    best = Some(place);
                }
                if width >= px(420.) && boxes.len() == pills.len() {
                    return best;
                }
            }
            if best.as_ref().is_some_and(|p| p.count == pills.len()) {
                break;
            }
        }
        best
    }
}

impl Cluster {
    pub(super) fn place(&mut self, pills: Vec<Pill>, view: BoxPx, tiles: &[BoxPx]) {
        let tiles: Vec<_> = tiles.iter().map(|tile| tile.dilate(px(PLATE))).collect();
        self.arrange(pills, view.dilate(px(-PLATE)), &tiles);
        self.plate = self
            .visible
            .iter()
            .map(|(b, _)| *b)
            .reduce(|a, b| a.union(&b))
            .map(|all| all.dilate(px(PLATE)));
    }

    fn arrange(&mut self, mut pills: Vec<Pill>, view: BoxPx, tiles: &[BoxPx]) {
        self.visible.clear();
        if self.page >= pills.len() {
            self.page = 0;
        }
        pills.drain(..self.page);
        let Some(place) = Place::find(view, tiles, &pills) else {
            return;
        };
        if place.count < pills.len() || self.page > 0 {
            // Leave a way through even a long playlist collection on a phone.
            let total = pills.len();
            pills.truncate(place.count);
            loop {
                let next = if pills.len() == total {
                    0
                } else {
                    self.page + pills.len()
                };
                pills.push(Pill::new("more", t!("tile_settings.more"), Action::Page(next)));
                if pack(&pills, place.width, place.rows).len() == pills.len() {
                    break;
                }
                pills.pop();
                if pills.len() == 1 {
                    let room = place.width - px(PITCH);
                    if let Some(first) = pills.first_mut() {
                        first.limit = Some(room);
                    }
                    pills.push(
                        Pill::new("more", t!("tile_settings.ellipsis"), Action::Page(self.page + 1))
                            .spoken(t!("tile_settings.more"))
                            .compact(),
                    );
                    break;
                }
                pills.pop();
            }
        }
        let boxes = pack(&pills, place.width, place.rows);
        let offset = place.offset(&boxes, view);
        for (mut b, pill) in boxes.into_iter().zip(pills) {
            b.origin += offset;
            pill.place(b, &mut self.visible);
        }
        self.index = self.index.min(self.visible.len().saturating_sub(1));
        if self
            .visible
            .get(self.index)
            .is_some_and(|(_, p)| matches!(p.action, Action::Quiet))
        {
            self.index = self
                .visible
                .iter()
                .position(|(_, p)| !matches!(p.action, Action::Quiet))
                .unwrap_or_default();
        }
    }
}
