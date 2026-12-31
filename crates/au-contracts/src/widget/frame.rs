//! What a widget draws.

use serde::{Deserialize, Serialize};

use crate::home::{ArtState, Fit};
use crate::ids::{CoverId, TrackId};
use crate::theme::Rgba;

/// The finished tree of one tile, with all values filled in. Every platform draws it with its normal elements.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetFrame {
    pub root: Node,
    /// Changes with the tree. 0: nothing was drawn yet.
    pub revision: u64,
}

document! {
    /// How a visualiser is drawn. The sizes are in percent of what the style does by itself. What a style does not have,
    /// it ignores.
    pub struct SpectrumLook: Default {
        /// Of the bars, dots and lines: 10 to 200.
        pub thickness: u16 = 100,
        /// How far it moves: 20 to 150.
        pub length: u16 = 100,
        /// The corners of the bars, from 0 (square) to 100 (half circles).
        pub rounding: u16 = 0,
        /// Splits the bars into blocks.
        pub segments: bool = false,
        /// The marks above the bars and dots, and the outline of the ring.
        pub tips: bool = false,
        /// 50 to 400.
        pub tip_size: u16 = 100,
        /// The fainter second layer.
        pub echo: bool = false,
        /// The hole of the ring and the burst: 40 to 160.
        pub hole: u16 = 100,
        /// Hangs from the top.
        pub flip: bool = false,
        /// The bass in the middle, and both sides the same.
        pub centred: bool = false,
        /// The colour gets weaker towards the end of a bar.
        pub fade: bool = true,
    }
}

impl SpectrumLook {
    pub fn is_usual(&self) -> bool {
        *self == Self::default()
    }

    /// Whatever somebody has written, it can be drawn.
    pub fn clamped(self) -> Self {
        Self {
            thickness: self.thickness.clamp(10, 200),
            length: self.length.clamp(20, 150),
            rounding: self.rounding.min(100),
            tip_size: self.tip_size.clamp(50, 400),
            hole: self.hole.clamp(40, 160),
            ..self
        }
    }
}

/// One JSON object, `kind` names the block.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    #[serde(flatten)]
    pub block: Block,
    #[serde(flatten)]
    pub common: Common,
}

document! {
    /// What every block can have.
    pub struct Common: Default {
        /// The id that `WidgetIntent::Press` carries.
        pub press: Option<String> = None,
        /// The same for a long press.
        pub hold: Option<String> = None,
        pub grow: f32 = 0.0,
        pub w: Option<f32> = None,
        pub h: Option<f32> = None,
        /// Moves the drawing to the right, without moving its neighbours. Negative: to the left.
        pub dx: f32 = 0.0,
        /// The same downwards.
        pub dy: f32 = 0.0,
        /// Degrees clockwise. Only a cover, a picture and an icon can lie at an angle.
        pub turn: f32 = 0.0,
        /// How far it rises while the pointer is on it or it has the focus.
        pub lift: f32 = 0.0,
        pub pad: f32 = 0.0,
        pub fill: Option<Color> = None,
        pub round: f32 = 0.0,
        pub opacity: f32 = 1.0,
        pub enter: Enter = Enter::None,
        /// Visual identity within one widget, independent of the press target.
        pub key: Option<String> = None,
        /// 0 to 1, how much it follows the beat.
        pub pulse: f32 = 0.0,
        /// For screen readers.
        pub label: Option<String> = None,
    }
}

/// Lengths are units of the lobby. A block of a newer widget that this app does not know is `Space`: the core puts it there
/// and names the problem.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum Block {
    Column {
        gap: f32,
        align: Align,
        justify: Justify,
        children: Vec<Node>,
    },
    Row {
        gap: f32,
        align: Align,
        justify: Justify,
        children: Vec<Node>,
    },
    /// On top of each other.
    Stack {
        children: Vec<Node>,
    },
    Grid {
        columns: u8,
        gap: f32,
        children: Vec<Node>,
    },
    Scroll {
        children: Vec<Node>,
    },
    Carousel {
        every_s: f32,
        children: Vec<Node>,
    },
    Text {
        value: TextValue,
        role: TextRole,
        color: Color,
        align: TextAlign,
        lines: u8,
        scale: f32,
    },
    Cover {
        of: Option<CoverId>,
        size: f32,
    },
    Picture {
        art: ArtState,
        fit: Fit,
    },
    Icon {
        name: String,
        size: f32,
        color: Color,
    },
    /// The moving sign of the widget this frame belongs to.
    Emblem {
        size: f32,
    },
    Bar {
        value: NumberValue,
        color: Color,
        track: Color,
    },
    Ring {
        value: NumberValue,
        size: f32,
        width: f32,
        color: Color,
        track: Color,
        /// In its middle.
        children: Vec<Node>,
    },
    Chart {
        values: Vec<f32>,
        style: ChartStyle,
        color: Color,
    },
    Stars {
        value: u8,
        track: Option<TrackId>,
    },
    Spectrum {
        /// Any visualiser.
        style: String,
        bars: u8,
        color: Color,
        #[serde(default, skip_serializing_if = "SpectrumLook::is_usual")]
        look: SpectrumLook,
    },
    /// The line being sung.
    Lyric {
        lines: u8,
        translation: bool,
        color: Color,
    },
    Button {
        icon: Option<String>,
        text: Option<String>,
        look: ButtonLook,
    },
    Slider {
        of: Bind,
        color: Color,
    },
    Toggle {
        of: Bind,
        icon: Option<String>,
        color: Color,
    },
    #[default]
    Space,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum TextValue {
    Fixed(String),
    Live(Live),
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum NumberValue {
    Fixed(f32),
    Live(Live),
}

/// Values that change all the time. The screen fills them in by itself in every picture it draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Live {
    Position,
    Left,
    Progress,
    Volume,
    Level,
    Beat,
    Clock,
    Sleep,
}

/// What a slider or a toggle is connected to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum Bind {
    Volume,
    Position,
    Speed,
    Pitch,
    Crossfade,
    Shuffle,
    Repeat,
    Liked,
    Muted,
    Eq,
    Autoplay,
    Ambient { sound: String },
}

/// One string in JSON: `"accent"` names a colour of the theme, `"#E9B44C"` is a fixed one.
/// A finished frame may also hold `"cover:42"`, the main colour of that cover, and `"coverInk:42"`, readable on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[non_exhaustive]
pub enum Color {
    Token(String),
    Fixed(Rgba),
}

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        if text.starts_with('#') {
            text.parse().map(Self::Fixed)
        } else {
            Ok(Self::Token(text))
        }
    }
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        match color {
            Color::Token(name) => name,
            Color::Fixed(color) => color.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum TextRole {
    Display,
    Title,
    #[default]
    Body,
    Label,
    Mono,
    Numeral,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Justify {
    #[default]
    Start,
    Center,
    End,
    Between,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum TextAlign {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Enter {
    #[default]
    None,
    Fade,
    Slide,
    Type,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ChartStyle {
    #[default]
    Bars,
    Line,
    Heat,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ButtonLook {
    Filled,
    #[default]
    Soft,
    Plain,
}
