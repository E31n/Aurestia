//! The lobby: a scene, a character, a skin and tiles, as a document that people change, save and share.

mod art;
mod editing;
mod skin;

use serde::de::value::MapAccessDeserializer;
use serde::de::{IntoDeserializer, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Value, json};

use crate::theme::Rgba;
use crate::widget::Permission;

pub use self::art::*;
pub use self::editing::*;
pub use self::skin::*;

document! {
    pub struct HomeDoc {
        /// Files without a version are always from the original format.
        pub schema: u32 = 1,
        pub id: String = String::new(),
        pub name: String = String::new(),
        pub scene: Scene = Scene::default(),
        pub hero: Option<Hero> = None,
        pub skin: SkinRef = SkinRef::default(),
        pub motion: Motion = Motion::default(),
        pub layouts: Layouts = Layouts::default(),
    }
}

impl Default for HomeDoc {
    fn default() -> Self {
        Self {
            schema: Self::SCHEMA,
            id: String::new(),
            name: String::new(),
            scene: Scene::default(),
            hero: None,
            skin: SkinRef::default(),
            motion: Motion::default(),
            layouts: Layouts::default(),
        }
    }
}

impl HomeDoc {
    /// The newest one this app can read completely.
    pub const SCHEMA: u32 = 1;
}

/// A place. In documents `[x, y]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "[f32; 2]", into = "[f32; 2]")]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// In documents `[w, h]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "[f32; 2]", into = "[f32; 2]")]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

/// In documents `[x, y, w, h]`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "[f32; 4]", into = "[f32; 4]")]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl TryFrom<[f32; 2]> for Point {
    type Error = &'static str;
    fn try_from(values: [f32; 2]) -> Result<Self, Self::Error> {
        if !values.into_iter().all(f32::is_finite) {
            return Err("expected finite coordinates");
        }
        let [x, y] = values;
        Ok(Self { x, y })
    }
}
impl From<Point> for [f32; 2] {
    fn from(p: Point) -> Self {
        [p.x, p.y]
    }
}
impl TryFrom<[f32; 2]> for Size {
    type Error = &'static str;
    fn try_from(values: [f32; 2]) -> Result<Self, Self::Error> {
        if !values.into_iter().all(f32::is_finite) {
            return Err("expected finite coordinates");
        }
        let [w, h] = values;
        Ok(Self { w, h })
    }
}
impl From<Size> for [f32; 2] {
    fn from(s: Size) -> Self {
        [s.w, s.h]
    }
}
impl TryFrom<[f32; 4]> for Rect {
    type Error = &'static str;
    fn try_from(values: [f32; 4]) -> Result<Self, Self::Error> {
        if !values.into_iter().all(f32::is_finite) {
            return Err("expected finite coordinates");
        }
        let [x, y, w, h] = values;
        Ok(Self { x, y, w, h })
    }
}
impl From<Rect> for [f32; 4] {
    fn from(r: Rect) -> Self {
        [r.x, r.y, r.w, r.h]
    }
}

document! {
    /// The background.
    pub struct Scene: Default {
        pub art: ArtRef = ArtRef::Builtin { id: "dawn-relay".into() },
        pub fit: Fit = Fit::Cover,
        /// What must stay visible, 0 to 1.
        pub focal: Point = Point { x: 0.5, y: 0.5 },
        pub scale: f32 = 1.0,
        pub dim: f32 = 0.0,
        pub blur: f32 = 0.0,
        pub parallax: f32 = 0.02,
        pub effects: Vec<Effect> = Vec::new(),
        pub reactions: Vec<Reaction> = Vec::new(),
    }
}

document! {
    /// The character.
    pub struct Hero {
        pub art: ArtRef,
        /// Where its feet stand, 0 to 1 of the window.
        pub anchor: Point = Point { x: 0.5, y: 1.0 },
        /// 1 is as high as the window.
        pub height: f32 = 1.0,
        pub flip: bool = false,
        pub parallax: f32 = 0.05,
        pub idle: Idle = Idle::Still,
        pub reactions: Vec<Reaction> = Vec::new(),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Fit {
    #[default]
    Cover,
    Contain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Idle {
    #[default]
    Still,
    Breathe,
    Sway,
}

document! {
    pub struct Effect {
        pub effect: EffectKind,
        pub amount: f32 = 1.0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum EffectKind {
    Embers,
    Snow,
    Rain,
    Petals,
    Dust,
    Sparks,
    Shards,
    Scanlines,
    Grain,
    /// Five strings that swing with the music, one per band. They can be plucked.
    Strings,
}

document! {
    /// What a picture does. Everything that is set happens at the same time.
    pub struct Reaction {
        pub when: Trigger,
        /// The part of the picture that answers, 0 to 1. `None`: all of it.
        pub spot: Option<Rect> = None,
        pub clip: Option<ArtRef> = None,
        pub gesture: Option<Gesture> = None,
        pub say: Option<String> = None,
        pub sound: Option<SoundRef> = None,
        /// Only for `Tap`, `Double` and `Hold`: what the user does on purpose.
        pub action: Option<Action> = None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Trigger {
    Tap,
    Double,
    Hold,
    Hover,
    /// The lobby appears.
    Open,
    /// A new song starts.
    Song,
    Like,
    /// Lasts as long as music plays.
    Playing,
    /// Lasts as long as nothing plays.
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Gesture {
    Hop,
    Nod,
    Shake,
    /// Notes fly off where it was touched.
    Notes,
}

document! {
    pub struct SkinRef: Default {
        pub id: String = "aurestia.signal".into(),
        pub accent: Accent = Accent::Auto,
    }
}

/// In documents `"auto"`, `"neutral"` or a colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[non_exhaustive]
pub enum Accent {
    /// Follows the cover of the playing song.
    #[default]
    Auto,
    /// Greys only, the same for every song.
    Neutral,
    Fixed {
        color: Rgba,
    },
}

impl TryFrom<String> for Accent {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match text.as_str() {
            "auto" => Ok(Self::Auto),
            "neutral" => Ok(Self::Neutral),
            _ => text.parse().map(|color| Self::Fixed { color }),
        }
    }
}

impl From<Accent> for String {
    fn from(accent: Accent) -> Self {
        match accent {
            Accent::Auto => "auto".into(),
            Accent::Neutral => "neutral".into(),
            Accent::Fixed { color } => color.into(),
        }
    }
}

document! {
    /// How much moves. 0 is off, 1 is normal.
    pub struct Motion: Default {
        pub pointer: f32 = 1.0,
        pub gyro: f32 = 1.0,
        pub beat: f32 = 1.0,
        /// Particles, emblems, light.
        pub idle: f32 = 1.0,
    }
}

document! {
    pub struct Layouts: Default {
        pub landscape: Layout = Layout::default(),
        pub portrait: Layout = Layout::default(),
    }
}

document! {
    pub struct Layout: Default {
        /// Later ones lie on top.
        pub tiles: Vec<Tile> = Vec::new(),
        /// Number of tile entries below the character, including hidden ones.
        pub hero_index: u16 = 0,
    }
}

document! {
    pub struct Tile {
        pub id: String,
        pub widget: String,
        /// In units of the canvas: 160 × 90, or 90 × 160.
        pub rect: Rect,
        pub pin: Option<Pin> = None,
        pub style: TileStyle = TileStyle::default(),
        /// The widget's own settings for this tile.
        pub config: Value = json!({}),
        pub actions: TileActions = TileActions::default(),
        pub hidden: bool = false,
        pub locked: bool = false,
    }
}

/// The edges something keeps to when the window changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pin {
    pub x: PinX,
    pub y: PinY,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum PinX {
    Left,
    Center,
    Right,
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum PinY {
    Top,
    Middle,
    Bottom,
    Stretch,
}

document! {
    pub struct TileActions: Default {
        pub tap: Option<Action> = None,
        pub double: Option<Action> = None,
        /// Also the right mouse button.
        pub hold: Option<Action> = None,
        pub scroll_up: Option<Action> = None,
        pub scroll_down: Option<Action> = None,
    }
}

/// Any feature of the app, by the names in `plan/contracts/07-widgets.md`. Reading also takes a bare name.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    pub name: String,
    #[serde(skip_serializing_if = "no_arguments")]
    pub args: Value,
    /// `None`: set by the user of this device, may do everything. Else it came with a pack, and this is all it may do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grants: Option<Vec<Permission>>,
}

fn no_arguments(args: &Value) -> bool {
    args.as_object().is_some_and(|fields| fields.is_empty())
}

impl Action {
    /// One the user chose, without arguments.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            args: json!({}),
            grants: None,
        }
    }
}

impl<'de> Deserialize<'de> for Action {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        // An untagged enum would lose where a mistake is, and with it the whole action.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Full {
            name: String,
            args: Option<Value>,
            grants: Option<Vec<Permission>>,
        }
        struct NameOrFull;
        impl<'de> Visitor<'de> for NameOrFull {
            type Value = Action;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("the name of an action, or an object with its name")
            }
            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Action, E> {
                Ok(Action::new(name))
            }
            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Action, A::Error> {
                let Full { name, args, grants } = Full::deserialize(MapAccessDeserializer::new(map))?;
                Ok(Action {
                    name,
                    args: args.unwrap_or_else(|| json!({})),
                    grants,
                })
            }
        }
        from.deserialize_any(NameOrFull)
    }
}

document! {
    /// `None` means "as the skin says".
    pub struct TileStyle: Default {
        pub variant: Variant = Variant::Tile,
        pub fill: Option<Paint> = None,
        pub picture: Option<ArtRef> = None,
        pub ink: Option<String> = None,
        pub accent: Option<String> = None,
        pub border: Option<Stroke> = None,
        pub corner: Option<Corner> = None,
        pub corner_size: Option<f32> = None,
        pub shadow: Option<f32> = None,
        pub frosted: Option<bool> = None,
        pub opacity: Option<f32> = None,
        pub pad: Option<f32> = None,
        pub font: Option<FontRef> = None,
        pub text_scale: Option<f32> = None,
        /// How far each corner of the card is moved: top left, top right, bottom right, bottom left.
        pub lean: Option<[Point; 4]> = None,
        pub mirror: Option<bool> = None,
    }
}

/// What kind of tile it is. A skin has a look for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", remote = "Self")]
#[non_exhaustive]
pub enum Variant {
    Hero,
    #[default]
    Tile,
    Accent,
    Quiet,
    Bubble,
    Banner,
    Chip,
    Gauge,
    Bare,
}

// By way of a string. Only then does the path of a mistake name the key in `Skin::looks`, and only that look is left out.
impl Serialize for Variant {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        Self::serialize(self, to)
    }
}

impl<'de> Deserialize<'de> for Variant {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let name = String::deserialize(from)?;
        Self::deserialize(name.into_deserializer())
    }
}
