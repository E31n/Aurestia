//! Drawing the shared blurred cover behind a page (`veil`) or aligned inside a sheet (`frosted`).

use gpui_kit::{
    App, BorderStyle, Bounds, Corners, Edges, Hsla, IntoElement, ObjectFit, Pixels, Point, RenderOnce, Styled as _,
    Window, canvas, px, quad,
};

use super::store;
use crate::theme::Tokens;

/// How strongly a frosted sheet tints the blurred cover behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FrostLevel {
    /// Navigation rails, top bars and bottom player bars.
    #[default]
    Sheet,
    /// Panels, menus and dialogs with much text on them.
    Strong,
}

/// Fills its parent with the shared blurred cover behind `veil`. Without a cover, draws `background`.
#[derive(IntoElement)]
pub struct Veil {
    detailed: bool,
    monochrome: bool,
    radius: Corners<Pixels>,
}

/// Fills its parent with the shared blurred cover behind `veil`. Place it inside a positioned container.
pub fn veil() -> Veil {
    Veil {
        detailed: false,
        monochrome: false,
        radius: Corners::default(),
    }
}

impl Veil {
    /// Use the visualizer's softly warped cover instead of the window's aligned sheet.
    pub fn detailed(mut self) -> Self {
        self.detailed = true;
        self
    }

    /// Desaturate only this stage, without invalidating the shared image.
    pub fn monochrome(mut self, enabled: bool) -> Self {
        self.monochrome = enabled;
        self
    }

    pub fn rounded(mut self, radius: Pixels) -> Self {
        self.radius = Corners::from(radius);
        self
    }
}

impl RenderOnce for Veil {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let radius = self.radius;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let tokens = *Tokens::get(cx);
                if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
                    return;
                }
                if self.detailed
                    && let Some(image) = store::detailed(cx)
                {
                    // The visualizer light is already shaded. Fit the entire
                    // cover to this stage, even when it is in a side panel.
                    let mut picture = bounds;
                    if crate::motion::Category::Visualizer.enabled(cx) && crate::motion::Category::Covers.enabled(cx) {
                        // Drift within 7% overscan, driven by the existing
                        // visualizer clock. No separate timer or image update.
                        let (s, c) = crate::visualizer::turn(cx).sin_cos();
                        picture.size.width = bounds.size.width * 1.07;
                        picture.size.height = bounds.size.height * 1.07;
                        picture.origin.x += bounds.size.width * (0.035 * (s - 1.0));
                        picture.origin.y += bounds.size.height * (0.035 * (c - 1.0));
                    }
                    if let Err(error) = window.paint_image(bounds, picture, radius, image, 0, self.monochrome) {
                        tracing::debug!(%error, "could not paint the visualizer background");
                    }
                } else if let Some(image) = store::current(cx) {
                    paint_aligned_slice(bounds, radius, image, tokens.veil, self.monochrome, window);
                } else {
                    paint_fill(bounds, radius, tokens.background, window);
                }
            },
        )
        .absolute()
        .inset_0()
    }
}

/// Fills its parent with the exact part of the shared blurred cover that lies behind it, under `sheet` or
/// `sheet_strong`. Without a cover, draws plain `surface`.
#[derive(IntoElement)]
pub struct Frosted {
    level: FrostLevel,
    radius: Corners<Pixels>,
}

/// A frosted sheet background. Place it as the first child of a `relative().overflow_hidden()` container.
pub fn frosted(level: FrostLevel) -> Frosted {
    Frosted {
        level,
        radius: Corners::default(),
    }
}

impl Frosted {
    pub fn rounded(mut self, radius: Pixels) -> Self {
        self.radius = Corners::from(radius);
        self
    }

    pub fn rounded_corners(mut self, radius: Corners<Pixels>) -> Self {
        self.radius = radius;
        self
    }
}

impl RenderOnce for Frosted {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let level = self.level;
        let radius = self.radius;
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                let tokens = *Tokens::get(cx);
                let Some(image) = store::current(cx) else {
                    paint_fill(bounds, radius, tokens.surface, window);
                    return;
                };
                let tint = match level {
                    FrostLevel::Sheet => tokens.sheet,
                    FrostLevel::Strong => tokens.sheet_strong,
                };
                paint_aligned_slice(bounds, radius, image, tint, false, window);
            },
        )
        .absolute()
        .inset_0()
    }
}

fn paint_aligned_slice(
    bounds: Bounds<Pixels>,
    radius: Corners<Pixels>,
    image: std::sync::Arc<gpui_kit::RenderImage>,
    tint: Hsla,
    monochrome: bool,
    window: &mut Window,
) {
    if bounds.size.width <= px(0.0) || bounds.size.height <= px(0.0) {
        return;
    }
    let viewport = Bounds {
        origin: Point::default(),
        size: window.viewport_size(),
    };
    let image_bounds = ObjectFit::Cover.get_bounds(viewport, image.size(0));
    if let Err(error) = window.paint_image(bounds, image_bounds, radius, image, 0, monochrome) {
        tracing::debug!(%error, "the backdrop slice could not be painted");
    }
    paint_fill(bounds, radius, tint, window);
}

fn paint_fill(bounds: Bounds<Pixels>, radius: Corners<Pixels>, colour: Hsla, window: &mut Window) {
    window.paint_quad(quad(
        bounds,
        radius,
        colour,
        Edges::default(),
        Hsla::default(),
        BorderStyle::default(),
    ));
}
