//! Sound for the lobby and the player. All visible canvases share one analysis of the tap.

mod curve;
mod draw;
mod signal;
mod wave;

use gpui_kit::{AnyElement, App, Bounds, ContentMask, Hsla, IntoElement as _, Pixels, Styled as _, Window, canvas};

pub use self::signal::DisplayFrame;
pub use self::wave::steady_wave;
use crate::{Registry, Tokens};

pub fn register(_: &mut Registry) {}

/// The bass level (0..1) of the most recently read frame.
pub fn bass(cx: &App) -> f32 {
    signal::bass(cx)
}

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
    Line,
    Fill,
    TextWave,
}

impl Kind {
    pub const ALL: [Self; 12] = [
        Self::Bars,
        Self::Mirror,
        Self::Ring,
        Self::Burst,
        Self::Wave,
        Self::Strings,
        Self::Dots,
        Self::Ascii,
        Self::Spectrogram,
        Self::Line,
        Self::Fill,
        Self::TextWave,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|style| style.name().eq_ignore_ascii_case(name))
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
            Self::Line => "line",
            Self::Fill => "fill",
            Self::TextWave => "text-wave",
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
            let visible = bounds
                .intersect(&window.content_mask().bounds)
                .intersect(&window.visual_viewport_bounds());
            if visible.is_empty() {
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
