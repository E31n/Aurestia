//! Skin paths are monochrome atlas entries. A turn, slide or blink is a timed scene
//! transformation, so GPUI can present it without running the element tree again.

use std::time::Duration;

use au_contracts::home::{Layer, LayerMotion, PinX, PinY};
use au_theme::skin::{DrawnLayer, DrawnOrnament};
use au_ui_kit::colour;
use au_ui_kit::visualizer::{DisplayFrame, Style, spectrum};
use gpui_kit::{
    Bounds, Div, Easing, Hsla, ParentElement as _, Pixels, Styled as _, TimedTransformation, Transformation, Window,
    div, point, px, radians, size, svg,
};

use crate::card;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tempo {
    fps: Option<u8>,
    seconds: f32,
    pub(crate) playing: bool,
    pub(crate) pulse: f32,
}

impl Tempo {
    pub fn new(visible: bool, reduced: bool, playing: bool, idle: f32, bpm: f32) -> Self {
        let active = visible && !reduced;
        let rate = if bpm > 0. && bpm.is_finite() { bpm } else { 120. };
        let fps = (active && idle > 0.).then_some(if playing { 60 } else { 30 });
        Self {
            fps,
            seconds: 60. / rate / idle.max(0.01),
            playing: active && playing,
            pulse: 0.,
        }
    }

    pub fn fps(&self) -> Option<u8> {
        self.fps
    }

    pub fn animation(self, layer: &Layer, span: f32) -> Option<TimedTransformation> {
        let fps = self.fps?;
        let period = Duration::try_from_secs_f32(layer.beats * self.seconds).ok()?;
        let animation = TimedTransformation::new(period).with_max_fps(f32::from(fps));
        let by = layer.by;
        let shift = px(by * span / 100.);
        let end = match layer.motion {
            LayerMotion::Spin => return Some(animation.to(Transformation::rotate(radians(by.to_radians())))),
            LayerMotion::Swing => Transformation::rotate(radians(by.to_radians())),
            LayerMotion::SlideX => Transformation::translate(point(shift, px(0.))),
            LayerMotion::SlideY => Transformation::translate(point(px(0.), shift)),
            LayerMotion::Blink => Transformation::alpha((1. - by.abs()).clamp(0., 1.)),
            _ => return None,
        };
        Some(animation.to(end).alternate().with_easing(Easing::EaseInOut))
    }
}

/// Only a bass-driven layer needs fresh samples. All such layers read the kit's shared analysis.
struct Kick {
    image: std::sync::Arc<gpui_kit::RenderImage>,
    by: f32,
}

impl Style for Kick {
    fn paint(
        &self,
        frame: &DisplayFrame,
        bounds: Bounds<Pixels>,
        _: u8,
        sensitivity: f32,
        _: [Hsla; 3],
        window: &mut Window,
    ) {
        let bass = frame.bars().iter().take(8).copied().fold(0., f32::max);
        let amount = (bass * sensitivity).clamp(0., 1.);
        let scale = 1. + (self.by / 100.).clamp(-0.08, 0.08) * amount;
        let size = size(bounds.size.width * scale, bounds.size.height * scale);
        let expanded = Bounds::centered_at(bounds.center(), size);
        if let Err(error) = window.paint_image(expanded, expanded, Default::default(), self.image.clone(), 0, false) {
            tracing::debug!(%error, "could not draw a skin layer");
        }
    }
}

/// The layer's 100 × 100 box stretched to `w` × `h`. GPUI keeps the proportions of a drawing whatever it says, so the
/// stretching is part of the drawing.
///
/// On a leaning card the drawing falls or rises by `slope` along its width, like the edge it stands at.
fn shape(layer: &Layer, w: f32, h: f32, slope: f32) -> String {
    let stroke = if let Some(width) = layer.line {
        let dash = layer.dash.iter().map(f32::to_string).collect::<Vec<_>>().join(" ");
        format!(r#"fill="none" stroke="currentColor" stroke-width="{width}" stroke-dasharray="{dash}""#)
    } else {
        String::new()
    };
    let path = layer
        .path
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;");
    // Centre the padded view box on the layer's own pivot, since GPUI rotates about the sprite centre.
    let x = 100. - layer.pivot.x;
    let y = 100. - layer.pivot.y;
    let (wide, high) = (w * 2., h * 2.);
    let (sx, sy) = (w / 100., h / 100.);
    let skew = if slope == 0. {
        String::new()
    } else {
        format!("matrix(1 {slope} 0 1 0 {}) ", -slope * x * sx)
    };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {wide} {high}"><path transform="{skew}scale({sx} {sy}) translate({x} {y})" d="{path}" {stroke}/></svg>"#
    )
}

pub(crate) fn layers(
    items: &[DrawnLayer],
    w: f32,
    h: f32,
    tempo: Tempo,
    accent: Hsla,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> Div {
    leaning(items, (w, h, 0.), tempo, accent, window, cx)
}

fn leaning(
    items: &[DrawnLayer],
    (w, h, slope): (f32, f32, f32),
    tempo: Tempo,
    accent: Hsla,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> Div {
    let mut base = div().absolute().w(px(w)).h(px(h));
    for item in items {
        let l = &item.layer;
        let ink = if l.color == "accent" {
            accent
        } else {
            colour(item.color)
        }
        .opacity(l.opacity);
        let markup = shape(l, w, h, slope);
        let x = (l.pivot.x / 100. - 1.) * w;
        let y = (l.pivot.y / 100. - 1.) * h;
        let slot = div().absolute().left(px(x)).top(px(y)).w(px(w * 2.)).h(px(h * 2.));
        if matches!(l.motion, LayerMotion::Kick) && tempo.playing && tempo.pulse > 0. {
            let color: gpui_kit::Rgba = ink.to_rgb();
            let rgba = u32::from(color);
            let colored = markup.replace(
                "<svg ",
                &format!(
                    r##"<svg width="{}" height="{}" fill="#{:06x}" color="#{:06x}" opacity="{}" "##,
                    (w * 2.).ceil().clamp(1., 1024.),
                    (h * 2.).ceil().clamp(1., 1024.),
                    rgba >> 8,
                    rgba >> 8,
                    color.a
                ),
            );
            let data = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Svg, colored.into_bytes());
            if let Some(image) = std::sync::Arc::new(data).use_render_image(window, cx) {
                base = base.child(slot.child(spectrum(Kick { image, by: l.by }, 1, tempo.pulse, Some([ink; 3]))));
                continue;
            }
        }
        let mut icon = svg().data(markup.as_bytes()).size_full().text_color(ink);
        let span = if matches!(l.motion, LayerMotion::SlideY) { h } else { w };
        if let Some(animation) = tempo.animation(l, span) {
            icon = icon.with_timed_transformation(animation);
        }
        base = base.child(slot.child(icon));
    }
    base
}

pub(crate) fn ornament(
    item: &DrawnOrnament,
    bounds: Bounds<Pixels>,
    unit: f32,
    tempo: Tempo,
    accent: Hsla,
    window: &mut Window,
    cx: &mut gpui_kit::App,
) -> Div {
    let (width, height) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
    let (w, h) = (item.size.w * unit, item.size.h * unit);
    // Where the card leans out, what lies on it may follow.
    let space = card::reach(item.lean.as_ref()) * unit;
    let edge = px(-space);
    let mut group = div().absolute().left(edge).right(edge).top(edge).bottom(edge);
    if !item.outside {
        group = group.overflow_hidden();
    }
    let (rise, slope) = follow(item, width, unit);
    if w <= 0. || h <= 0. {
        return group;
    }
    let (x, cols) = match item.at.x {
        PinX::Stretch => (0., (width / w).ceil() as usize),
        PinX::Center => ((width - w) / 2., 1),
        PinX::Right => (width - w, 1),
        _ => (0., 1),
    };
    let (y, rows) = match item.at.y {
        PinY::Stretch => (0., (height / h).ceil() as usize),
        PinY::Middle => ((height - h) / 2., 1),
        PinY::Bottom => (height - h, 1),
        _ => (0., 1),
    };
    // Cap work even for a malformed, sub-pixel repeat size.
    for i in 0..cols.saturating_mul(rows).min(256) {
        let left = x + item.offset.x * unit + (i % cols) as f32 * w;
        let top = y + item.offset.y * unit + (i / cols) as f32 * h + rise + slope * left;
        group = group.child(
            leaning(&item.layers, (w, h, slope), tempo, accent, window, cx)
                .left(px(space + left))
                .top(px(space + top)),
        );
    }
    group
}

/// How far the edge an ornament stands at is moved at its left end, and how steep it is.
fn follow(item: &DrawnOrnament, width: f32, unit: f32) -> (f32, f32) {
    let Some([a, b, c, d]) = item.lean else { return (0., 0.) };
    let (left, right) = match item.at.y {
        PinY::Top => (a.y, b.y),
        PinY::Bottom => (d.y, c.y),
        _ => ((a.y + d.y) / 2., (b.y + c.y) / 2.),
    };
    (left * unit, (right - left) * unit / width.max(1.))
}

#[cfg(test)]
mod tests {
    use au_contracts::home::{Pin, Point, Size};

    use super::*;

    #[test]
    fn an_ornament_follows_the_edge_it_stands_at() {
        let lean = [(0., -1.), (0., 1.), (0., 2.), (0., 0.)].map(|(x, y)| Point { x, y });
        let mut item = DrawnOrnament {
            layers: Vec::new(),
            at: Pin {
                x: PinX::Left,
                y: PinY::Top,
            },
            offset: Point::default(),
            size: Size { w: 1., h: 1. },
            outside: false,
            lean: Some(lean),
        };
        assert_eq!(follow(&item, 100., 10.), (-10., 0.2));
        item.at.y = PinY::Bottom;
        assert_eq!(follow(&item, 100., 10.), (0., 0.2));
        item.lean = None;
        assert_eq!(follow(&item, 100., 10.), (0., 0.));
    }

    #[test]
    fn a_level_drawing_is_written_as_before() {
        let layer: Layer = serde_json::from_str(r#"{"path": "M0 0H9"}"#).expect("layer");
        assert!(shape(&layer, 20., 10., 0.).contains(r#"transform="scale("#));
        assert!(shape(&layer, 20., 10., 0.1).contains("matrix(1 0.1 0 1 0 -1)"));
    }
}
