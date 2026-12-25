use au_contracts::widget::ChartStyle;
use gpui_kit::{AnyElement, Bounds, Hsla, IntoElement as _, PathBuilder, Styled as _, canvas, fill, point, px, size};

pub(super) fn chart(values: &[f32], style: ChartStyle, ink: Hsla) -> AnyElement {
    let values = values.to_vec();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            if values.is_empty() || bounds.is_empty() {
                return;
            }
            let w = bounds.size.width.as_f32();
            let h = bounds.size.height.as_f32();
            let at = |x, y| bounds.origin + point(px(x), px(y));
            let max = values.iter().copied().fold(0., f32::max).max(f32::EPSILON);
            let n = values.len();
            let mut path = PathBuilder::stroke(px(1.5));
            let cols = n.min(7);
            let rows = n.div_ceil(cols);
            for (index, &v) in values.iter().enumerate() {
                let share = (v / max).clamp(0., 1.);
                match style {
                    ChartStyle::Line if n > 1 => {
                        let p = at(w * index as f32 / (n - 1) as f32, h * (1. - share));
                        if index == 0 {
                            path.move_to(p);
                        } else {
                            path.line_to(p);
                        }
                    }
                    ChartStyle::Heat => {
                        let (dx, dy) = (w / cols as f32, h / rows as f32);
                        let cell = Bounds {
                            origin: at(dx * (index % cols) as f32, dy * (index / cols) as f32),
                            size: size(px(dx * 0.9), px(dy * 0.9)),
                        };
                        window.paint_quad(fill(cell, ink.opacity(0.1 + 0.9 * share)));
                    }
                    _ => {
                        let dx = w / n as f32;
                        let bar = Bounds {
                            origin: at(dx * (index as f32 + 0.1), h * (1. - share)),
                            size: size(px(dx * 0.8), px(h * share)),
                        };
                        window.paint_quad(fill(bar, ink));
                    }
                }
            }
            if style == ChartStyle::Line
                && n > 1
                && let Ok(path) = path.build()
            {
                window.paint_path(path, ink);
            }
        },
    )
    .size_full()
    .into_any_element()
}
