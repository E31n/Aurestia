//! Sound for the lobby and the player. All visible canvases share one analysis of the tap.

mod draw;
mod signal;

use gpui_kit::{AnyElement, Bounds, ContentMask, Hsla, IntoElement as _, Pixels, Styled as _, Window, canvas, px};

pub use self::signal::DisplayFrame;
use crate::{Registry, Tokens};

pub fn register(_: &mut Registry) {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Bars,
    Mirror,
    Ring,
    Burst,
    Wave,
    Strings,
    Dots,
    Ascii,
    Spectrogram,
}

impl Kind {
    pub const ALL: [Self; 9] = [
        Self::Bars,
        Self::Mirror,
        Self::Ring,
        Self::Burst,
        Self::Wave,
        Self::Strings,
        Self::Dots,
        Self::Ascii,
        Self::Spectrogram,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name().eq_ignore_ascii_case(name))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Bars => "bars",
            Self::Mirror => "mirror",
            Self::Ring => "ring",
            Self::Burst => "burst",
            Self::Wave => "wave",
            Self::Strings => "strings",
            Self::Dots => "dots",
            Self::Ascii => "ascii",
            Self::Spectrogram => "spectrogram",
        }
    }
}

/// A style paints into the caller's rectangle. It never reads the tap or schedules frames itself.
pub trait Style: 'static {
    fn paint(
        &self,
        frame: &DisplayFrame,
        bounds: Bounds<Pixels>,
        bars: u8,
        sensitivity: f32,
        colors: [Hsla; 3],
        window: &mut Window,
    );
}

/// Fill the parent. Pass the skin's three colours, or None to follow the current album palette.
/// The host shares its UiCx once, as for covers and the backdrop.
pub fn spectrum(style: impl Style, bars: u8, sensitivity: f32, colors: Option<[Hsla; 3]>) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            if bounds.size.width <= px(0.0)
                || bounds.size.height <= px(0.0)
                || !bounds.intersects(&window.content_mask().bounds)
                || !bounds.intersects(&window.visual_viewport_bounds())
            {
                return;
            }
            let palette = colors.unwrap_or_else(|| {
                let t = Tokens::get(cx);
                [t.viz1, t.viz2, t.viz3]
            });
            if let Some(frame) = signal::current(window, cx) {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    style.paint(frame, bounds, bars, sensitivity, palette, window);
                });
            }
        },
    )
    .size_full()
    .into_any_element()
}
