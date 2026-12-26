//! How a lobby looks.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Pin, Point, Size, Variant};

document! {
    /// How the lobby looks. Lengths are units of the lobby. Colours are `#RRGGBB`, `#RRGGBBAA` or the name of a token.
    pub struct Skin {
        pub id: String,
        pub name: String,
        pub author: String = String::new(),
        pub license: String = String::new(),
        pub base: SkinBase = SkinBase::Dark,
        /// `Tile` is required. Every other variant falls back to it.
        pub looks: BTreeMap<Variant, TileLook>,
        pub fonts: SkinFonts = SkinFonts::default(),
        pub icon: IconStyle = IconStyle::default(),
        pub bar: AccentBar = AccentBar::default(),
        pub badge: BadgeStyle = BadgeStyle::default(),
        pub gauge: GaugeStyle = GaugeStyle::default(),
        pub motion: SkinMotion = SkinMotion::default(),
        /// By widget. They win over the widget's own.
        pub emblems: BTreeMap<String, Emblem> = BTreeMap::new(),
        pub ornaments: BTreeMap<Variant, Vec<Ornament>> = BTreeMap::new(),
        /// How titles are set on the looks that ask for it with `cutout`.
        pub cutout: Option<Cutout> = None,
        /// `press`, `open`, `back`, `swap` → a file of the skin.
        pub sfx: BTreeMap<String, String> = BTreeMap::new(),
    }
}

impl Default for Skin {
    /// The plainest one, in the colours of the theme.
    fn default() -> Self {
        let look = TileLook {
            fill: Paint::Solid("surface".into()),
            ink: "ink".into(),
            ink_muted: "inkMuted".into(),
            border: None,
            corner: Corner::Round,
            corner_size: 0.0,
            texture: None,
            frosted: false,
            shadow: 0.0,
            lean: None,
            glow: None,
            cutout: false,
            mirror: false,
        };
        Self {
            id: "plain".into(),
            name: "Plain".into(),
            author: String::new(),
            license: String::new(),
            base: SkinBase::Dark,
            looks: BTreeMap::from([(Variant::Tile, look)]),
            fonts: SkinFonts::default(),
            icon: IconStyle::default(),
            bar: AccentBar::default(),
            badge: BadgeStyle::default(),
            gauge: GaugeStyle::default(),
            motion: SkinMotion::default(),
            emblems: BTreeMap::new(),
            ornaments: BTreeMap::new(),
            cutout: None,
            sfx: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum SkinBase {
    Light,
    #[default]
    Dark,
}

document! {
    /// The moving sign of a widget, on a square of 100 × 100.
    pub struct Emblem: Default {
        /// The first one lies at the back. At most 16.
        pub layers: Vec<Layer> = Vec::new(),
    }
}

document! {
    /// One shape in one colour with one motion, so the graphics card can move it by itself.
    pub struct Layer {
        /// SVG path data.
        pub path: String,
        pub color: String = "ink".into(),
        /// Width of a line. `None`: filled.
        pub line: Option<f32> = None,
        pub dash: Vec<f32> = Vec::new(),
        pub opacity: f32 = 1.0,
        pub motion: LayerMotion = LayerMotion::Still,
        /// Length of one round.
        pub beats: f32 = 4.0,
        /// How far: degrees, or parts of 100. Below 0 the other way round.
        pub by: f32 = 0.0,
        pub pivot: Point = Point { x: 50.0, y: 50.0 },
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum LayerMotion {
    #[default]
    Still,
    Spin,
    Swing,
    SlideX,
    SlideY,
    Blink,
    /// Grows with the bass.
    Kick,
}

document! {
    /// Decoration of a tile: under the text, catches no press.
    pub struct Ornament {
        pub layers: Vec<Layer>,
        /// `Stretch` repeats it along the whole edge.
        pub at: Pin,
        pub offset: Point = Point::default(),
        pub size: Size,
        /// May leave the tile.
        pub outside: bool = false,
    }
}

document! {
    pub struct TileLook {
        pub fill: Paint,
        pub ink: String,
        pub ink_muted: String,
        pub border: Option<Stroke> = None,
        pub corner: Corner = Corner::Round,
        pub corner_size: f32 = 0.0,
        pub texture: Option<Texture> = None,
        pub frosted: bool = false,
        pub shadow: f32 = 0.0,
        /// How far each corner is moved: top left, top right, bottom right, bottom left. The content stays upright.
        pub lean: Option<[Point; 4]> = None,
        /// Light along the inside of the edge. The width is how far it reaches.
        pub glow: Option<Stroke> = None,
        /// Titles of one line are cut out of a newspaper, see `Skin::cutout`.
        pub cutout: bool = false,
        /// Rows run from right to left and words change sides, so a sign stands on the other side of its title.
        pub mirror: bool = false,
    }
}

document! {
    /// A title of letters cut out of a newspaper. Which piece a letter gets depends only on its place.
    pub struct Cutout {
        /// The first one is for the first letter, the others take turns.
        pub pieces: Vec<Piece>,
        /// Size of the title compared with an ordinary one.
        pub scale: f32 = 1.0,
        /// Runs from letter to letter. Its width is in parts of the size of the letters.
        pub thread: Option<Stroke> = None,
        /// Heads of pins where the thread turns.
        pub pins: bool = false,
    }
}

document! {
    /// One letter and the scrap it is printed on.
    pub struct Piece {
        pub font: FontRef = FontRef::default(),
        pub ink: String,
        /// `None`: the letter lies on the tile itself.
        pub fill: Option<String> = None,
        pub edge: Option<String> = None,
        /// A second print beside the first, a little off.
        pub shade: Option<String> = None,
        /// Of the scrap, in degrees.
        pub turn: f32 = 0.0,
        /// In parts of the size of the letters.
        pub rise: f32 = 0.0,
        pub scale: f32 = 1.0,
    }
}

/// In documents a colour, or `{ "angle": 90, "stops": [{ "at": 0, "color": "#FFFFFF" }, …] }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Paint {
    Solid(String),
    Linear { angle: f32, stops: Vec<Stop> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stop {
    pub at: f32,
    pub color: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Corner {
    Square,
    #[default]
    Round,
    Cut,
    /// A ragged edge. The corner size is how rough it is.
    Torn,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stroke {
    pub color: String,
    pub width: f32,
}

document! {
    pub struct Texture {
        pub file: String,
        pub opacity: f32 = 1.0,
        pub tile: bool = false,
    }
}

document! {
    pub struct SkinFonts: Default {
        pub display: FontRef = FontRef::default(),
        pub body: FontRef = FontRef::default(),
        pub numeral: FontRef = FontRef::default(),
        /// Labels in capitals.
        pub caps: bool = false,
        /// Space between the letters of labels, in parts of their size. The face brings it along; this is for measuring.
        pub tracking: f32 = 0.0,
        /// Of the small line under a title. `None`: as `body`.
        pub label: Option<FontRef> = None,
        /// Size of that line compared with an ordinary one, for faces that are small or wide.
        pub label_scale: f32 = 1.0,
    }
}

document! {
    pub struct FontRef: Default {
        /// A file of the skin. `None`: the app's own face.
        pub file: Option<String> = None,
        pub family: String = String::new(),
        pub weight: u16 = 400,
    }
}

document! {
    pub struct IconStyle: Default {
        /// A folder of SVGs in the skin. `None`: the app's icons.
        pub folder: Option<String> = None,
        pub stroke: f32 = 2.0,
        /// How visible the big icon behind a tile is.
        pub watermark: f32 = 0.0,
    }
}

document! {
    pub struct AccentBar: Default {
        pub edge: Edge = Edge::None,
        pub thickness: f32 = 0.5,
        pub overhang: f32 = 0.0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Edge {
    #[default]
    None,
    Top,
    Right,
    Bottom,
    Left,
}

document! {
    pub struct BadgeStyle: Default {
        pub fill: Paint = Paint::Solid("accent".into()),
        pub ink: String = "accentInk".into(),
        pub corner: Corner = Corner::Round,
    }
}

document! {
    pub struct GaugeStyle: Default {
        pub fill: String = "accent".into(),
        pub track: String = "border".into(),
        pub width: f32 = 1.0,
        pub round: bool = true,
    }
}

document! {
    pub struct SkinMotion: Default {
        pub entrance: Entrance = Entrance::Slide,
        pub press: Press = Press::Sink,
        pub beat: f32 = 1.0,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Entrance {
    #[default]
    Slide,
    Fade,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Press {
    #[default]
    Sink,
    Flash,
    Invert,
}
