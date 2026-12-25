use std::f32::consts::TAU;

use au_contracts::widget::{Block, NumberValue};
use au_ui_kit::motion::{Preset, spring};
use gpui_kit::{
    AnyElement, App, Bounds, Hsla, IntoElement as _, ParentElement as _, PathBuilder, Pixels, Styled as _, Window,
    canvas, div, point, px, relative,
};

use super::layout::Child;
use super::render::Part;

impl Part {
    pub fn gauge(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let style = &self.data.style;
        let block = &self.data.node.block;
        let (value, color, track) = match block {
            Block::Bar { value, color, track }
            | Block::Ring {
                value, color, track, ..
            } => (*value, color, track),
            _ => return div().into_any_element(),
        };
        let value = match value {
            NumberValue::Live(name) => self.number(name),
            NumberValue::Fixed(end) if style.animate => spring("gauge", end, Preset::Smooth, window, cx),
            NumberValue::Fixed(end) => end,
            _ => 0.,
        }
        .clamp(0., 1.);
        let (ink, track) = (style.color(color, window, cx), style.color(track, window, cx));
        if let Block::Ring { size, width, .. } = block {
            let stroke = style.px(*width);
            let circle = canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    arc(bounds, stroke, 1., track, window);
                    arc(bounds, stroke, value, ink, window);
                },
            )
            .absolute()
            .inset_0();
            let ring = div()
                .relative()
                .size(style.px(*size))
                .child(circle)
                .children(self.data.children.iter().map(Child::overlay));
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(ring)
                .into_any_element();
        }
        let radius = if style.gauge.round {
            style.px(style.gauge.width)
        } else {
            px(0.)
        };
        let bar = div()
            .w_full()
            .h(style.px(style.gauge.width).max(px(1.)))
            .max_h_full()
            .bg(track)
            .rounded(radius)
            .child(div().h_full().w(relative(value)).rounded(radius).bg(ink));
        div().size_full().flex().items_center().child(bar).into_any_element()
    }
}

fn arc(bounds: Bounds<Pixels>, width: Pixels, fraction: f32, ink: Hsla, window: &mut Window) {
    let diameter = bounds.size.width.min(bounds.size.height);
    let width = width.min(diameter);
    let radius = (diameter - width) / 2.;
    if width <= px(0.) || radius <= px(0.) || fraction <= 0. {
        return;
    }
    let at = |t: f32| {
        let (sin, cos) = (TAU * t).sin_cos();
        bounds.center() + point(radius * sin, -radius * cos)
    };
    let mut path = PathBuilder::stroke(width);
    path.move_to(at(0.));
    // Two arcs also cover a complete circle, where the SVG start and end coincide.
    for t in [fraction / 2., fraction] {
        path.arc_to(point(radius, radius), px(0.), false, true, at(t));
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, ink);
    }
}
