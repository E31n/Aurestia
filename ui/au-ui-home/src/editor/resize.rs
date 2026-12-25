//! Signed edges keep the opposite edge still, even at a size limit.
use au_contracts::home::{LayoutKind, Rect, Size};
use au_contracts::widget::WidgetInfo;
use gpui_kit::{CursorStyle, point, px};

use super::{At, BoxPx, room::canvas};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Edges(pub i8, pub i8);

impl Edges {
    pub fn handles(b: BoxPx) -> impl Iterator<Item = (At, Self)> {
        let frame = b.dilate(px(3.));
        [-1, 0, 1].into_iter().flat_map(move |x| {
            [-1, 0, 1].into_iter().filter_map(move |y| {
                let center = frame.center()
                    + point(
                        frame.size.width * (f32::from(x) / 2.),
                        frame.size.height * (f32::from(y) / 2.),
                    );
                (x != 0 || y != 0).then_some((center, Self(x, y)))
            })
        })
    }

    pub fn handle(b: BoxPx, at: At) -> Option<Self> {
        Self::handles(b)
            .filter_map(|(center, edges)| {
                let d = at - center;
                (d.x.abs() <= px(11.) && d.y.abs() <= px(11.)).then_some((d.x.abs() + d.y.abs(), edges))
            })
            .min_by(|a, b| a.0.as_f32().total_cmp(&b.0.as_f32()))
            .map(|(_, e)| e)
    }

    pub fn hit(bounds: BoxPx, at: At) -> Self {
        Self::handle(bounds, at).unwrap_or_default()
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
