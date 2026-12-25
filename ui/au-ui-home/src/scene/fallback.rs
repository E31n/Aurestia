//! A quiet ground in the colours of the theme while the selected picture loads, or when there is none.

use au_contracts::home::Hero;
use au_ui_kit::Tokens;
use gpui_kit::{Bounds, Div, Pixels, Styled as _, TimedTransformation, div, linear_color_stop, linear_gradient, px};

use super::MotionState;

pub fn sky(t: &Tokens) -> Div {
    div().absolute().inset_0().bg(linear_gradient(
        158.,
        linear_color_stop(t.surface_raised, 0.),
        linear_color_stop(t.background, 0.85),
    ))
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
