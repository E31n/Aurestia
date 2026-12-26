//! Sound for the lobby and the player. All visible canvases share one analysis of the tap.

mod curve;
mod draw;
mod signal;
mod wave;

use au_contracts::widget::SpectrumLook;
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

/// Something about a style that can be changed, beside the number of bars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Bars,
    Thickness,
    Length,
    Rounding,
    Segments,
    Tips,
    Echo,
    Hole,
    Flip,
    Centred,
    Fade,
}

impl Kind {
    /// What makes a difference for this style, in the order it is offered.
    pub fn parts(self) -> &'static [Part] {
        use Part::{Bars, Centred, Echo, Fade, Flip, Hole, Length, Rounding, Segments, Thickness, Tips};
        match self {
            Self::Bars => &[Bars, Thickness, Length, Rounding, Tips, Segments, Fade, Centred, Flip],
            Self::Mirror => &[
                Bars, Thickness, Length, Rounding, Tips, Echo, Segments, Fade, Centred, Flip,
            ],
            Self::Ring => &[Bars, Thickness, Length, Hole, Tips, Echo, Fade, Flip],
            Self::Burst => &[Bars, Thickness, Length, Hole, Tips, Echo, Fade, Flip],
            Self::Wave => &[Thickness, Length, Echo, Flip],
            Self::Strings => &[Thickness, Length, Flip],
            Self::Dots => &[Bars, Thickness, Length, Tips, Echo, Centred, Flip],
            Self::Ascii => &[Bars, Thickness, Length, Centred, Flip],
            Self::Spectrogram => &[Flip],
            Self::Line => &[Bars, Thickness, Length, Echo, Centred, Flip],
            Self::Fill => &[Bars, Thickness, Length, Echo, Fade, Centred, Flip],
            Self::TextWave => &[Bars, Thickness, Length, Echo, Centred, Flip],
        }
    }

    /// The style as somebody has set it up.
    pub fn with(self, look: SpectrumLook) -> Looked {
        Looked {
            kind: self,
            look,
            rotate: false,
        }
    }
}

/// A style and what was changed about it.
#[derive(Clone, Debug)]
pub struct Looked {
    kind: Kind,
    look: SpectrumLook,
    rotate: bool,
}

impl Looked {
    /// Slowly spins the ring and burst rays while audio is playing.
    pub fn rotate(mut self, rotate: bool) -> Self {
        self.rotate = rotate;
        self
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
