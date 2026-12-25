//! A layered sunrise and a paper silhouette while the selected pictures load.
//! Keep the shapes as theme inks, including in light and high-contrast modes.

use au_contracts::home::Hero;
use au_ui_kit::Tokens;
use gpui_kit::{
    Bounds, Div, Hsla, ParentElement as _, Pixels, Styled as _, TimedTransformation, div, linear_color_stop,
    linear_gradient, px, svg,
};

use super::MotionState;

fn path(data: &str, w: f32, h: f32, ink: Hsla) -> gpui_kit::Svg {
    let (sx, sy) = (w / 100., h / 100.);
    let xml = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><path transform="scale({sx} {sy})" d="{data}"/></svg>"#
    );
    svg()
        .absolute()
        .inset_0()
        .size_full()
        .data(xml.as_bytes())
        .text_color(ink)
}

pub fn sky(view: Bounds<Pixels>, t: &Tokens) -> Div {
    let (w, h) = (view.size.width.as_f32().max(1.), view.size.height.as_f32().max(1.));
    let mut sky = div().absolute().inset_0().bg(linear_gradient(
        158.,
        linear_color_stop(t.background, 0.06),
        linear_color_stop(t.surface_raised, 0.92),
    ));
    let radius = w.min(h) * 0.32;
    let halo = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><defs><radialGradient id="g"><stop stop-opacity=".65"/><stop offset="1" stop-opacity="0"/></radialGradient></defs><circle cx="50" cy="50" r="50" fill="url(#g)"/><circle cx="50" cy="50" r="23" fill-opacity=".5"/><circle cx="50" cy="50" r="30" fill="none" stroke="black" stroke-width=".2"/></svg>"#;
    sky = sky.child(
        svg()
            .data(halo.as_bytes())
            .absolute()
            .size(px(radius * 2.))
            .left(px(w * 0.38 - radius))
            .top(px(h * 0.39 - radius))
            .text_color(t.accent.opacity(0.38)),
    );
    for (ridge, ink) in [
        (
            "M0 32L18 46 29 42 54 62 73 34 83 38 100 20V100H0Z",
            t.ink_muted.opacity(0.12),
        ),
        ("M0 61L27 52 45 65 78 45 90 50 100 41V100H0Z", t.accent.opacity(0.1)),
        (
            "M0 49L15 66 34 62 61 75 78 60 100 58V100H0Z",
            t.background.opacity(0.68),
        ),
        ("M0 72Q33 91 64 77T100 63V100H0Z", t.surface.opacity(0.8)),
        ("M0 88L31 81 50 91 75 83 100 76V100H0Z", t.background.opacity(0.86)),
    ] {
        sky = sky.child(path(ridge, w, h, ink));
    }
    sky
}

/// Bound the atlas footprint for oversized pictures. GPUI scales about the
/// sprite centre, so the smaller raster must still be centred on the artwork.
pub(super) fn slot(bounds: Bounds<Pixels>, hero: &Hero, flip: bool, motion: MotionState) -> (Div, TimedTransformation) {
    let (w, h) = (bounds.size.width, bounds.size.height);
    let scale = (w.max(h) / px(960.)).max(1.);
    let (sw, sh) = (w / scale, h / scale);
    let layer = div().absolute().left((w - sw) * 0.5).top((h - sh) * 0.5).w(sw).h(sh);
    (layer, motion.hero(hero.idle, h, scale, flip))
}

pub fn muse(bounds: Bounds<Pixels>, hero: &Hero, motion: MotionState, t: &Tokens) -> Div {
    let (mut group, timing) = slot(bounds, hero, hero.flip, motion);
    let (w, h) = (bounds.size.width.as_f32().max(1.), bounds.size.height.as_f32().max(1.));
    for (shape, color) in [
        ("M53 12Q33 10 33 26L26 45 38 42 28 54 69 42 64 22Z", t.ink_subtle),
        ("M43 20Q39 33 49 34L47 40 60 38 57 32Q67 29 63 19Z", t.surface_raised),
        ("M33 25Q35 9 52 11Q65 11 68 23L55 18 47 26 45 21 36 33Z", t.ink_muted),
        ("M35 37L52 34 64 36 72 44 65 62 81 100H21L34 62 25 47Z", t.surface),
        ("M37 36L54 44 65 36 60 67 72 100H43L49 59Z", t.ink_muted.opacity(0.46)),
        ("M34 37L19 59 5 70 25 63 26 75 39 55 46 45Z", t.ink_subtle),
        ("M38 34L62 32 57 40 42 41 22 49 4 48 26 43Z", t.accent),
        ("M40 20Q34 21 37 27L43 28 45 22ZM48 48L54 48 53 52 48 52Z", t.accent),
    ] {
        group = group.child(path(shape, w, h, color).with_timed_transformation(timing));
    }
    group
}
