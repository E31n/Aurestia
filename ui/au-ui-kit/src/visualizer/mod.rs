//! Sound for the lobby and the player. All visible canvases share one analysis of the tap.

mod curve;
mod draw;
mod signal;
mod wave;

use au_contracts::widget::SpectrumLook;
use gpui_kit::{AnyElement, App, Bounds, ContentMask, Hsla, IntoElement as _, Pixels, Styled as _, Window, canvas};

pub use self::signal::DisplayFrame;
pub use self::wave::steady_wave;
use crate::motion::{playback_frame, spectrum_frame, widget_frame};
use crate::{Registry, Tokens};

pub fn register(_: &mut Registry) {}

/// Sample before measuring the cover. Paint will reuse the same frame.
pub fn art_bass(window: &mut Window, cx: &mut App) -> f32 {
    signal::current(window, cx, playback_frame).map_or(0.0, |f| f.art_bass)
}

pub(crate) fn turn(cx: &App) -> f32 {
    signal::turn(cx)
}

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
    Spokes,
    Halo,
    Ridges,
    Matrix,
    Led,
    AsciiLine,
    TextWave,
}

impl Kind {
    pub const ALL: [Self; 18] = [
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
        Self::Spokes,
        Self::Halo,
        Self::Ridges,
        Self::Matrix,
        Self::Led,
        Self::AsciiLine,
        Self::TextWave,
    ];

    /// Styles with an opening for circular cover art and optional rotation.
    pub fn around_art(self) -> bool {
        matches!(self, Self::Ring | Self::Burst | Self::Spokes | Self::Halo)
    }

    /// Radius as a share of the shorter side. The cover and the live drawing
    /// must use exactly the same bass pulse, even at the widest hole setting.
    pub fn art_radius(self, hole: f32, bass: f32) -> f32 {
        if self == Self::Halo {
            let base = if hole > 1.0 {
                0.29 + (hole - 1.0) * (0.118 / 0.6)
            } else {
                0.29 * hole
            };
            (base * (1.0 + 0.12 * bass)).clamp(0.10, 0.44)
        } else {
            (0.24 + 0.03 * bass) * hole
        }
    }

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
            Self::Spokes => "spokes",
            Self::Halo => "halo",
            Self::Ridges => "ridges",
            Self::Matrix => "matrix",
            Self::Led => "led",
            Self::AsciiLine => "ascii-line",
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
            Self::Ring | Self::Burst => &[Bars, Thickness, Length, Hole, Tips, Echo, Fade, Flip],
            Self::Spokes | Self::Halo => &[Bars, Thickness, Length, Hole, Fade, Flip],
            Self::Ridges => &[Thickness, Length, Fade, Flip],
            Self::Matrix => &[Bars, Thickness, Length, Fade, Centred],
            Self::Led => &[Bars, Thickness, Length, Tips, Fade, Centred, Flip],
            Self::AsciiLine => &[Bars, Thickness, Length, Centred, Flip],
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
            gradient: None,
            album: None,
        }
    }
}

/// A style and what was changed about it.
#[derive(Clone, Debug)]
pub struct Looked {
    kind: Kind,
    look: SpectrumLook,
    rotate: bool,
    // Unset for widgets, which keep the palette supplied by their own skin.
    gradient: Option<bool>,
    album: Option<[Hsla; 4]>,
}

impl Looked {
    /// Slowly spins styles around the cover while audio is playing.
    pub fn rotate(mut self, rotate: bool) -> Self {
        self.rotate = rotate;
        self
    }

    /// Bind the stage and its previews to one current scheme and fill preference.
    pub fn appearance(self, cx: &App) -> Self {
        self.album(crate::backdrop::visualizer_colors(Tokens::color_style(cx), cx))
            .gradient(Tokens::get(cx).gradient_enabled())
    }

    /// Use the global colour mode, including for miniature previews.
    pub fn gradient(mut self, enabled: bool) -> Self {
        self.gradient = Some(enabled);
        self
    }

    /// Give the full stage and the chooser the same album-derived ink.
    pub fn album(mut self, colors: [Hsla; 4]) -> Self {
        self.album = Some(colors);
        self
    }

    fn palette(&self, colors: [Hsla; 3], drift: f32) -> [Hsla; 3] {
        let colors = self.album.map_or(colors, |[a, b, c, _]| [a, b, c]);
        match self.gradient {
            None => colors,
            Some(false) => [colors[0]; 3],
            Some(true) => {
                // The audio clock already stops on pause and with reduced motion. Shift the
                // stops together so every preview follows the same continuous colour cycle.
                let phase = drift * 3.0;
                let t = phase.fract();
                let blend = t * t * (3.0 - 2.0 * t);
                std::array::from_fn(|i| {
                    let start = (i + phase as usize) % 3;
                    crate::theme::mix(colors[start], colors[(start + 1) % 3], blend)
                })
            }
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
    plot(style, bars, sensitivity, colors, false, playback_frame)
}

/// Lobby tiles share their wake-up with progress bars and live lyrics.
pub fn widget_spectrum(style: impl Style, bars: u8, sensitivity: f32, colors: Option<[Hsla; 3]>) -> AnyElement {
    plot(style, bars, sensitivity, colors, false, widget_frame)
}

/// Give fast-changing traces their own display cadence, leaving small widgets,
/// thumbnails and the slower circular styles on the economical playback clock.
pub fn stage_spectrum(style: Looked, bars: u8, sensitivity: f32, colors: Option<[Hsla; 3]>) -> AnyElement {
    let fast = matches!(
        style.kind,
        Kind::Bars | Kind::Mirror | Kind::Line | Kind::Fill | Kind::Wave
    );
    plot(
        style,
        bars,
        sensitivity,
        colors,
        false,
        if fast { spectrum_frame } else { playback_frame },
    )
}

/// Only the chooser uses a static example when no sound is playing. The stage always shows the tap.
pub fn preview(style: Looked, sensitivity: f32, playing: bool) -> AnyElement {
    plot(style, 12, sensitivity, None, !playing, playback_frame)
}

fn plot(
    style: impl Style,
    bars: u8,
    sensitivity: f32,
    colors: Option<[Hsla; 3]>,
    example: bool,
    schedule: fn(&Window, &mut App),
) -> AnyElement {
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
                if t.gradient_enabled() {
                    [t.viz1, t.viz2, t.viz3]
                } else {
                    [t.viz1; 3]
                }
            });
            let frame = if example {
                Some(signal::example())
            } else {
                signal::current(window, cx, schedule)
            };
            if let Some(frame) = frame {
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    style.paint(frame, bounds, bars, sensitivity, palette, window);
                });
            }
        },
    )
    .size_full()
    .into_any_element()
}
