//! Signed edges keep the opposite edge still, even at a size limit.
use au_contracts::home::{LayoutKind, Rect, Size};
use au_contracts::widget::WidgetInfo;
use gpui_kit::{CursorStyle, point, px};

use super::{At, BoxPx, room::canvas};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Edges(pub i8, pub i8);

impl Edges {
    pub fn hit(bounds: BoxPx, at: At) -> Self {
        let side = |a: f32, b: f32| {
            if a <= 8. && a < b {
                -1
            } else if b <= 8. && b < a {
                1
            } else {
                0
            }
        };
        let a = at - bounds.origin;
        let b = bounds.bottom_right() - at;
        Self(side(a.x.as_f32(), b.x.as_f32()), side(a.y.as_f32(), b.y.as_f32()))
    }

    pub fn cursor(self) -> CursorStyle {
        match self {
            Self(0, 0) => CursorStyle::OpenHand,
            Self(0, _) => CursorStyle::ResizeUpDown,
            Self(_, 0) => CursorStyle::ResizeLeftRight,
            Self(x, y) if x == y => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::ResizeUpRightDownLeft,
        }
    }

    pub fn pull(self, r: Rect, delta: At, unit: f32, kind: LayoutKind, widget: Option<&WidgetInfo>) -> (Rect, At) {
        let (cw, ch) = canvas(kind);
        let (min, max) = widget.map_or((Size { w: 6., h: 5. }, Size { w: cw, h: ch }), |i| (i.min, i.max));
        let axis = |edge: i8, pos: f32, length: f32, d: f32, range: (f32, f32), limit: f32| {
            if edge == 0 {
                return (pos, length, 0.);
            }
            let space = if edge < 0 { pos + length } else { limit - pos };
            let low = range.0.min(space);
            let wanted = length + f32::from(edge) * d / unit;
            let actual = wanted.clamp(low, range.1.min(space).max(low));
            let give = 4. * ((wanted - actual) * unit / 20.).tanh();
            (if edge < 0 { pos + length - actual } else { pos }, actual, give)
        };
        let (x, w, gx) = axis(self.0, r.x, r.w, delta.x.as_f32(), (min.w.max(6.), max.w), cw);
        let (y, h, gy) = axis(self.1, r.y, r.h, delta.y.as_f32(), (min.h.max(5.), max.h), ch);
        (Rect { x, y, w, h }, point(px(gx), px(gy)))
    }
}
