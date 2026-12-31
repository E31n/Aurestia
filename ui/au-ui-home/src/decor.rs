//! What keeps still in a skin is one picture for all its layers. A layer that moves is a monochrome atlas entry: a turn,
//! slide or blink is a timed scene transformation, so GPUI can present it without running the element tree again.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::home::{Layer, LayerMotion, PinX, PinY};
use au_theme::skin::{DrawnLayer, DrawnOrnament};
use au_ui_kit::colour;
use au_ui_kit::drawing::{Drawing, drawing, extent};
use au_ui_kit::visualizer::{DisplayFrame, Style, widget_spectrum};
use gpui_kit::{
    App, Bounds, Div, Easing, Hsla, ParentElement as _, Pixels, Rgba, Styled as _, TimedTransformation, Transformation,
    Window, div, point, px, radians, size, svg,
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
        // The period below still follows BPM. Match the cadence of the
        // background effects instead of presenting the whole window at 60 Hz.
        let fps = (active && idle > 0.).then_some(30);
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
        self.scaled(layer, span, 1.)
    }

    /// For a mask that is drawn in another size than it is shown.
    fn scaled(self, layer: &Layer, span: f32, scale: f32) -> Option<TimedTransformation> {
        let fps = self.fps?;
        let period = Duration::try_from_secs_f32(layer.beats * self.seconds).ok()?;
        let fit = |pose: Transformation| pose.with_scaling(size(scale, scale));
        let animation = TimedTransformation::new(period)
            .with_max_fps(f32::from(fps))
            .from(fit(Transformation::default()));
        let by = layer.by;
        let shift = px(by * span / 100.);
        let end = match layer.motion {
            LayerMotion::Spin => return Some(animation.to(fit(Transformation::rotate(radians(by.to_radians()))))),
            LayerMotion::Swing => Transformation::rotate(radians(by.to_radians())),
            LayerMotion::SlideX => Transformation::translate(point(shift, px(0.))),
            LayerMotion::SlideY => Transformation::translate(point(px(0.), shift)),
            LayerMotion::Blink => Transformation::alpha((1. - by.abs()).clamp(0., 1.)),
            _ => return None,
        };
        Some(animation.to(fit(end)).alternate().with_easing(Easing::EaseInOut))
    }
}

/// Only a bass-driven layer needs fresh samples. All such layers read the kit's shared analysis.
struct Kick {
    drawing: Arc<Drawing>,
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
        self.drawing.paint(Bounds::centered_at(bounds.center(), size), window);
    }
}

/// The path of a layer in its own 100 × 100 units.
fn path(layer: &Layer) -> String {
    let stroke = if let Some(width) = layer.line {
        let dash = layer.dash.iter().map(f32::to_string).collect::<Vec<_>>().join(" ");
        format!(r#"fill="none" stroke="currentColor" stroke-width="{width}" stroke-dasharray="{dash}""#)
    } else {
        r#"fill="currentColor""#.to_owned()
    };
    let path = layer
        .path
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;");
    format!(r#"d="{path}" {stroke}"#)
}

/// From units of a layer to a picture that starts at `from`, with the box of 100 × 100 stretched to `w` × `h`. GPUI keeps
/// the proportions of a drawing whatever it says, so the stretching is part of the drawing.
///
/// On a leaning card the drawing falls or rises by `slope` along its width, like the edge it stands at.
fn stretch(from: (f32, f32), w: f32, h: f32, slope: f32) -> String {
    let (x, y) = (-from.0, -from.1);
    let (sx, sy) = (w / 100., h / 100.);
    let skew = if slope == 0. {
        String::new()
    } else {
        format!("matrix(1 {slope} 0 1 0 {}) ", -slope * x * sx)
    };
    format!("{skew}scale({sx} {sy}) translate({x} {y})")
}

/// Paths may leave their own box. So a layer has room from 100 before its pivot to 100 after it, which also puts the
/// pivot in the middle: GPUI rotates about the centre of a sprite.
fn start(layer: &Layer) -> (f32, f32) {
    (layer.pivot.x - 100., layer.pivot.y - 100.)
}

/// One layer, or only the part of it in `view`: left, top, width and height.
fn part(layer: &Layer, w: f32, h: f32, slope: f32, [x, y, wide, high]: [f32; 4]) -> String {
    let place = stretch(start(layer), w, h, slope);
    let path = path(layer);
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {wide} {high}"><path transform="{place}" {path}/></svg>"#
    )
}

fn shape(layer: &Layer, w: f32, h: f32, slope: f32) -> String {
    part(layer, w, h, slope, [0., 0., w * 2., h * 2.])
}

fn ink(item: &DrawnLayer, accent: Hsla) -> Hsla {
    let own = if item.layer.color == "accent" {
        accent
    } else {
        colour(item.color)
    };
    own.opacity(item.layer.opacity)
}

/// Layers that keep still, drawn together, and the place for them.
fn still(
    items: &[DrawnLayer],
    (w, h, slope): (f32, f32, f32),
    accent: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Option<(Div, Arc<Drawing>)> {
    let mut paths = String::new();
    let (mut from, mut to) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
    for item in items {
        let (x, y) = start(&item.layer);
        from = (from.0.min(x), from.1.min(y));
        to = (to.0.max(x + 200.), to.1.max(y + 200.));
        let ink = Rgba::from(ink(item, accent));
        let rgb = u32::from(ink) >> 8;
        let path = path(&item.layer);
        let _ = write!(paths, r##"<path color="#{rgb:06x}" opacity="{}" {path}/>"##, ink.a);
    }
    let (across, down) = ((to.0 - from.0) / 100., (to.1 - from.1) / 100.);
    let area = size(px(across * w), px(down * h));
    let svg = |wide: u32, high: u32| {
        let (wide, high) = (wide as f32, high as f32);
        let place = stretch(from, wide / across, high / down, slope);
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{wide}" height="{high}" viewBox="0 0 {wide} {high}"><g transform="{place}">{paths}</g></svg>"#
        )
    };
    // Match GPUI’s two samples per axis for small emblems with hairline strokes.
    // Larger ornaments stay at screen resolution to keep their textures small.
    let samples = if area.width.max(area.height).as_f32() * window.scale_factor() <= 512. {
        size(area.width * 2., area.height * 2.)
    } else {
        area
    };
    let drawing = drawing(
        (&paths, format!("{from:?} {to:?} {slope:.4}")),
        samples,
        svg,
        window,
        cx,
    )?;
    let slot = div()
        .absolute()
        .left(px(from.0 / 100. * w))
        .top(px(from.1 / 100. * h))
        .w(area.width)
        .h(area.height);
    Some((slot, drawing))
}

/// The size for which a moving layer is drawn: a little larger than it is shown, in few steps, because GPUI keeps the
/// mask of every size it was ever asked for. It draws them at twice their size, so even the last step is sharp up to 2048.
fn step(side: f32) -> f32 {
    [32., 45., 64., 91., 128., 181., 256., 362., 512., 724.]
        .into_iter()
        .find(|step| *step >= side)
        .unwrap_or(1024.)
}

/// Where a moving layer has something to show, from its start to its end: left, top, right and bottom in the picture
/// that `shape` makes. The scene leaves out what is not in view at the start, and sorts by this box.
fn reach(layer: &Layer, w: f32, h: f32, slope: f32, cx: &mut App) -> Option<[f32; 4]> {
    let [x0, y0, x1, y1] = extent(&shape(layer, w, h, slope), cx)?;
    let [x0, y0, x1, y1] = [x0 * w * 2., y0 * h * 2., x1 * w * 2., y1 * h * 2.];
    let far = |from: f32, to: f32, middle: f32| (middle - from).max(to - middle);
    let shift = layer.by.abs() / 100.;
    let [x0, y0, x1, y1] = match layer.motion {
        LayerMotion::Spin | LayerMotion::Swing => {
            let radius = far(x0, x1, w).max(far(y0, y1, h));
            [w - radius, h - radius, w + radius, h + radius]
        }
        LayerMotion::SlideX => [x0 - shift * w, y0, x1 + shift * w, y1],
        LayerMotion::SlideY => [x0, y0 - shift * h, x1, y1 + shift * h],
        _ => [x0, y0, x1, y1],
    };
    let tenth = |v: f32| (v * 10.).round() / 10.;
    Some([tenth(x0), tenth(y0), tenth(x1), tenth(y1)])
}

/// GPUI can only turn or move the mask of a single colour by itself, so each of these is one of its own.
fn moving(
    item: &DrawnLayer,
    (w, h, slope): (f32, f32, f32),
    tempo: Tempo,
    accent: Hsla,
    window: &Window,
    cx: &mut App,
) -> Option<Div> {
    let layer = &item.layer;
    let side = w.max(h) * window.scale_factor();
    let larger = step(side) / side;
    // Rounded, so that the same shape in another size is the same text.
    let (dw, dh) = ((w * larger * 10.).round() / 10., (h * larger * 10.).round() / 10.);
    let slope = (slope * 10_000.).round() / 10_000.;
    let [x0, y0, x1, y1] = reach(layer, dw, dh, slope, cx)?;
    let (wide, high) = (x1 - x0, y1 - y0);
    let markup = part(layer, dw, dh, slope, [x0, y0, wide, high]);
    let (left, top) = (start(layer).0 / 100. * w, start(layer).1 / 100. * h);
    let mut icon = svg().data(markup.as_bytes()).size_full().text_color(ink(item, accent));
    let span = if matches!(layer.motion, LayerMotion::SlideY) {
        h
    } else {
        w
    };
    let scale = 1. / larger;
    icon = match tempo.scaled(layer, span, scale) {
        Some(animation) => icon.with_timed_transformation(animation),
        None => icon.with_transformation(Transformation::scale(size(scale, scale))),
    };
    // Its centre is where the centre of the smaller one belongs.
    let slot = div()
        .absolute()
        .left(px(left + (x0 + x1) / 2. * scale - wide / 2.))
        .top(px(top + (y0 + y1) / 2. * scale - high / 2.))
        .w(px(wide))
        .h(px(high));
    Some(slot.child(icon))
}

pub(crate) fn layers(
    items: &[DrawnLayer],
    w: f32,
    h: f32,
    tempo: Tempo,
    accent: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    leaning(items, (w, h, 0.), tempo, accent, window, cx)
}

fn leaning(
    items: &[DrawnLayer],
    space: (f32, f32, f32),
    tempo: Tempo,
    accent: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let (w, h, _) = space;
    let mut base = div().absolute().w(px(w)).h(px(h));
    if w <= 0. || h <= 0. {
        return base;
    }
    let rests = |item: &DrawnLayer| item.layer.motion == LayerMotion::Still;
    for run in items.chunk_by(|a, b| rests(a) && rests(b)) {
        let (first, kick) = (&run[0], run[0].layer.motion == LayerMotion::Kick);
        if !rests(first) && !kick {
            base = base.children(moving(first, space, tempo, accent, window, cx));
            continue;
        }
        let Some((slot, drawing)) = still(run, space, accent, window, cx) else {
            continue;
        };
        base = base.child(if kick && tempo.playing && tempo.pulse > 0. {
            let by = first.layer.by;
            slot.child(widget_spectrum(Kick { drawing, by }, 1, tempo.pulse, Some([accent; 3])))
        } else {
            slot.child(drawing.element())
        });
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
    cx: &mut App,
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

    #[test]
    fn a_moving_layer_is_drawn_in_few_sizes_and_never_too_small() {
        let mut steps = Vec::new();
        for side in 20..=1024 {
            let side = side as f32;
            assert!(step(side) >= side && step(side) <= side.max(23.) * 1.42, "{side}");
            steps.push(step(side) as u32);
        }
        steps.dedup();
        assert_eq!(steps.len(), 11);
    }
}
