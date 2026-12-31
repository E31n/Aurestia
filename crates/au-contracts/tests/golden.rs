//! Everything that crosses a border is written and read exactly as the examples in `golden/` show, one per line.
//!
//! After a change of the types run this with `UPDATE_GOLDEN=1` set, then look at the difference.
#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::{self, Debug, Display};
use std::fs;
use std::path::{Path, PathBuf};

use au_contracts::platform::crossing;
use serde::de::value::StrDeserializer;
use serde::de::{self, DeserializeOwned, DeserializeSeed, Deserializer, MapAccess, Visitor};
use serde::{Serialize, forward_to_deserialize_any};
use serde_json::Value;

type Check = fn(&str, &str, &[Value]) -> Result<Vec<Value>, Box<dyn Error>>;

macro_rules! ids {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {
        const IDS: &[(&str, Check)] = &[
            $((stringify!($name), check::<au_contracts::ids::$name>),)+
            ("WidgetId", check::<au_contracts::ids::WidgetId>),
        ];
    };
}
include!("../src/id_names.rs");

macro_rules! types {
    ($($module:ident: $($name:ident),+;)+) => {
        const TYPES: &[(&str, &[(&str, Check)])] =
            &[("ids", IDS), $((stringify!($module), &[$((stringify!($name), check::<au_contracts::$module::$name>)),+])),+];
    };
}

types! {
    audio: PlayToken, PlayItem, MixPlan, AudioEvent, OutputDevice, OutputKind, Span, AmbientLayer, TapInfo,
        DspSettings, GainMode, EqCurve, EqBand, EqShape;
    engine: Notice, NoticeLevel, UiRequest, Intent, PlaybackIntent, SleepMode, QueueIntent, PlayTarget, Start,
        ShuffleMode, RepeatMode, MixKind, LibraryIntent, PlaylistCover, PlaylistIntent, Spot, SourceIntent, LyricsIntent,
        ThemeIntent, HomeIntent, WidgetIntent, DownloadIntent, SettingsIntent, LoginService, SoundIntent,
        ConnectIntent, FileInput, PlaybackSlice, PlayStatus, SleepState, QueueSlice, QueueItem, ItemOrigin,
        QueueSummary, LibrarySlice, SourcesSlice, SourceStatus, SourceState, PluginChange, CatalogPlugin, PluginCatalog, PluginInstall, PluginStatus, PluginState,
        PluginOption, PluginOptionKind, LyricsSlice, ThemeSlice, HomeSlice,
        WidgetsSlice, DownloadsSlice, SettingsSlice, LoginStatus, LoginState, SoundSlice, EqProfile, EqOrigin,
        DeviceProfile, SystemSlice, SystemWarning, ConnectSlice, LinkState, PeerDevice, DeviceKind, RoomState,
        Person, Query, RestorePreview, PlaylistArtwork, QueryResult, TrackFilter, AlbumFilter, TrackSort, TrackSortKey, AlbumSort, AlbumSortKey,
        RecentKind, StatsRange, SmartRules, Rule, RuleField, RuleOp, RuleValue, QueueEntry, MixCard,
        HeadphoneHit, TrackPage, AlbumPage, ArtistPage, QueuePage, AlbumDetail, ArtistDetail, FolderPage,
        FolderEntry, SearchHits, LyricHit, LiveHit, RecentItem, Bookmark, StatsReport, Ranked, DayTotal,
        CoverData, DownloadItem, DownloadState, Quality, ShuffleRules, TranslateService, CloseAction,
        SettingKey;
    error: CoreError, ErrorCode;
    home: HomeDoc, Point, Size, Rect, Scene, Hero, Fit, Idle, Effect, EffectKind, Reaction, Trigger, Gesture,
        SkinRef, Accent, Motion, Layouts, Layout, Tile, Pin, PinX, PinY, TileActions, Action, TileStyle,
        Variant, ArtRef, SoundRef, ArtState, ArtProblem, ArtPreview, Skin, SkinBase, Emblem, Layer, LayerMotion,
        Ornament, Cutout, Piece, TileLook, Paint, Stop, Corner, Stroke, Texture, SkinFonts, FontRef, IconStyle, AccentBar,
        Edge, BadgeStyle, GaugeStyle, SkinMotion, Entrance, Press, LayoutKind, EditOp, TileMove, EditError,
        PresetSummary, LobbyPreview, PackReview;
    json: Problem;
    library: KeyedName, KeyedAlbum, KeyedTrack, UpsertStats, StateField, Outgoing, DictionaryAction;
    lyrics: LyricsDoc, SyncLevel, LyricsOrigin, LyricLine, LyricWord, Ruby, Voice, RawLyrics, LyricsFormat,
        LyricsLayer, LyricsChoice, LyricsState, LyricLayers, Cursor;
    model: Track, ArtistRef, AlbumRef, TrackState, TrackVersion, Availability, AudioFormat, Codec, ReplayGain,
        Trim, MusicalKey, Album, Artist, Playlist, PlaylistKind, SyncState, MatchKey;
    nav: RouteKind, Route;
    platform: Private, Dirs, Network, Battery, FileInfo, Service;
    provider: SourceKind, SourceConfig, Health, Stamp, ScanBatch, SyncCursor, RemoteTrack, StreamRequest,
        StreamSource, Header, PlaybackReport, ReportState, RemotePlaylist, PlaylistWrite, SimilarItem,
        Capabilities;
    theme: Rgba, ThemeMode, ThemeTokens;
    widget: WidgetFrame, Node, Common, Block, SpectrumLook, TextValue, NumberValue, Live, Bind, Color, TextRole, Align,
        Justify, TextAlign, Enter, ChartStyle, ButtonLook, Permission, WidgetSource, WidgetKind, WidgetOrigin,
        WidgetInfo, WidgetState, WidgetReview, SettingField, FieldKind, WidgetCatalog, DataEntry, ActionEntry;
}

/// Types that never leave their side, and `Secret`, which has a test of its own.
const AT_HOME: &[&str] = &["Slices", "TaskHandle", "Secret", "OutputStreamInfo"];

#[test]
fn missing_custom_wire_forms_are_rejected() {
    use au_contracts::engine::SettingKey;
    use au_contracts::widget::Color;
    use serde_json::json;

    assert!(check::<Color>("widget", "Color", &[json!("accent")]).is_err());
    let closed = SettingKey::ALL
        .iter()
        .map(|key| json!(key.to_string()))
        .collect::<Vec<_>>();
    assert!(check::<SettingKey>("engine", "SettingKey", &closed).is_err());
    assert!(check::<String>("other", "Unregistered", &[json!("opaque")]).is_err());
}

#[test]
fn round_trips_every_type() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut wrong = Vec::new();
    for (module, types) in TYPES {
        let file = folder.join(format!("{module}.json"));
        let text = fs::read_to_string(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
        let mut golden: BTreeMap<String, Vec<Value>> = serde_json::from_str(&text).unwrap();
        let mut written = Vec::new();
        for (name, check) in *types {
            let examples = golden.remove(*name).unwrap_or_default();
            match crossing(|| check(module, name, &examples)) {
                Ok(again) => {
                    for (new, old) in again.iter().zip(&examples).filter(|(new, old)| new != old && !update) {
                        wrong.push(format!("{module}::{name}\n  example {old}\n  written {new}"));
                    }
                    let lines: Vec<String> = again.iter().map(Value::to_string).collect();
                    written.push(format!("{name:?}: [\n{}\n]", lines.join(",\n")));
                }
                Err(error) => wrong.push(format!("{module}::{name}: {error}")),
            }
        }
        wrong.extend(golden.keys().map(|name| format!("{module}::{name} is no type")));
        if update {
            fs::write(&file, format!("{{\n{}\n}}\n", written.join(",\n"))).unwrap();
        }
    }
    assert!(wrong.is_empty(), "{} problems\n{}", wrong.len(), wrong.join("\n"));
}

fn sources(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries
        .flat_map(|path| if path.is_dir() { sources(&path) } else { vec![path] })
        .collect()
}

#[test]
fn no_type_is_forgotten() {
    let listed: BTreeSet<&str> = TYPES
        .iter()
        .flat_map(|(_, types)| types.iter().map(|(name, _)| *name))
        .collect();
    let mut missing = Vec::new();
    for file in sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src")) {
        let source = fs::read_to_string(file).unwrap();
        for line in source.lines().map(str::trim_start) {
            let Some(rest) = line
                .strip_prefix("pub struct ")
                .or_else(|| line.strip_prefix("pub enum "))
            else {
                continue;
            };
            let name = rest.split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
            if !name.is_empty() && !listed.contains(name) && !AT_HOME.contains(&name) {
                missing.push(name.to_owned());
            }
        }
    }
    assert!(
        missing.is_empty(),
        "add these to the list above, with examples: {missing:?}"
    );
}

/// Reads the examples, writes them as JSON and MessagePack, reads both again. Returns what was written.
fn check<T: Serialize + DeserializeOwned + PartialEq + Debug>(
    module: &str,
    name: &str,
    examples: &[Value],
) -> Result<Vec<Value>, Box<dyn Error>> {
    let mut written = Vec::new();
    for example in examples {
        let value = T::deserialize(example).map_err(|error| format!("{error}\n  in {example}"))?;
        let text = serde_json::to_string(&value)?;
        let bytes = rmp_serde::to_vec_named(&value)?;
        for (again, by) in [
            (serde_json::from_str(&text)?, "JSON"),
            (rmp_serde::from_slice(&bytes)?, "MessagePack"),
        ] {
            if value != again {
                return Err(format!("{by} changes it\n  before {value:?}\n  after  {again:?}").into());
            }
        }
        written.push(serde_json::from_str(&text)?);
    }
    let (names, shown): (&[&str], BTreeSet<&str>) = match T::deserialize(Ask { done: false }) {
        Err(Names::Fields(names)) => (names, written.iter().take(1).flat_map(keys).collect()),
        Err(Names::Variants(names)) => (names, written.iter().filter_map(variant).collect()),
        _ if written.is_empty() => return Err("no example".into()),
        _ => {
            custom_forms(module, name, &written)?;
            return Ok(written);
        }
    };
    let missing: Vec<_> = names.iter().filter(|name| !shown.contains(*name)).collect();
    if missing.is_empty() {
        Ok(written)
    } else {
        Err(format!("no example shows {missing:?}").into())
    }
}

/// Serde cannot enumerate a hand-written deserializer or an untagged choice.
/// The rows already round-tripped, so classify their canonical JSON.
fn custom_forms(module: &str, name: &str, rows: &[Value]) -> Result<(), Box<dyn Error>> {
    let require = |label: &str, test: fn(&Value) -> bool| -> Result<(), String> {
        if rows.iter().any(test) {
            Ok(())
        } else {
            Err(format!("no example of {label}"))
        }
    };
    match (module, name) {
        // Each has a single representation. The IDs come from the declaration itself.
        ("ids", _)
        | ("audio", "PlayToken")
        | ("home", "Point" | "Size" | "Rect")
        | ("provider", "SyncCursor" | "Capabilities")
        | ("platform", "Private") => {}
        ("theme", "Rgba") => {
            require("opaque color", |v| v.as_str().is_some_and(|s| s.len() == 7))?;
            require("translucent color", |v| v.as_str().is_some_and(|s| s.len() == 9))?;
        }
        ("engine", "SettingKey") => {
            for key in au_contracts::engine::SettingKey::ALL {
                let key = key.to_string();
                if !rows.iter().any(|v| v == &key) {
                    return Err(format!("no example of {key}").into());
                }
            }
            require("UI key", |v| v.as_str().is_some_and(|s| s.starts_with("ui.")))?;
        }
        ("home", "Paint") => {
            require("solid", Value::is_string)?;
            require("linear", Value::is_object)?;
        }
        ("home", "Accent") => {
            require("automatic accent", |v| v == "auto")?;
            require("neutral accent", |v| v == "neutral")?;
            require("fixed accent", |v| v.as_str().is_some_and(|s| s.starts_with('#')))?;
        }
        ("home", "Action") => {
            require("local action", |v| v.get("grants").is_none())?;
            require("action with arguments and grants", |v| {
                v.get("args").is_some() && v.get("grants").is_some()
            })?;
        }
        ("widget", "Color") => {
            require("token", |v| v.as_str().is_some_and(|s| !s.starts_with('#')))?;
            require("fixed color", |v| v.as_str().is_some_and(|s| s.starts_with('#')))?;
        }
        ("widget", "Permission") => {
            require("storage", |v| v == "storage")?;
            require("action", |v| v.as_str().is_some_and(|s| s.starts_with("do:")))?;
            require("network", |v| v.as_str().is_some_and(|s| s.starts_with("net:")))?;
            require("topic", |v| {
                v.as_str()
                    .is_some_and(|s| s != "storage" && !s.starts_with("do:") && !s.starts_with("net:"))
            })?;
        }
        // FieldKind has its own complete set of examples. Here it must be flattened.
        ("widget", "SettingField") => {
            require("flattened field with default", |v| {
                ["key", "label", "kind", "default"]
                    .iter()
                    .all(|key| v.get(key).is_some())
            })?;
        }
        _ => return Err("unknown wire shape, add an explicit coverage check".into()),
    }
    Ok(())
}

fn keys(example: &Value) -> impl Iterator<Item = &str> {
    example
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.keys().map(String::as_str))
}

fn variant(example: &Value) -> Option<&str> {
    example.as_str().or_else(|| example.get("kind")?.as_str())
}

/// Asks a type for the names of its fields or variants, by offering it a variant that nobody has.
struct Ask {
    done: bool,
}

#[derive(Debug)]
enum Names {
    Fields(&'static [&'static str]),
    Variants(&'static [&'static str]),
    Unknown,
}

impl Display for Names {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl Error for Names {}

impl de::Error for Names {
    fn custom<T: Display>(_: T) -> Self {
        Self::Unknown
    }
    fn unknown_variant(_: &str, expected: &'static [&'static str]) -> Self {
        Self::Variants(expected)
    }
}

impl<'de> Deserializer<'de> for Ask {
    type Error = Names;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Names> {
        visitor.visit_map(self)
    }
    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Names> {
        Nobody.deserialize_any(visitor)
    }
    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Names> {
        if fields == ["kind", "value"] {
            visitor.visit_map(self)
        } else {
            Err(Names::Fields(fields))
        }
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Names> {
        Err(Names::Variants(variants))
    }
    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map identifier ignored_any
    }
}

impl<'de> MapAccess<'de> for Ask {
    type Error = Names;

    fn next_key_seed<K: DeserializeSeed<'de>>(&mut self, seed: K) -> Result<Option<K::Value>, Names> {
        // Once. Some types would go on collecting for ever.
        if std::mem::replace(&mut self.done, true) {
            return Ok(None);
        }
        seed.deserialize(StrDeserializer::new("kind")).map(Some)
    }
    fn next_value_seed<V: DeserializeSeed<'de>>(&mut self, seed: V) -> Result<V::Value, Names> {
        seed.deserialize(Nobody)
    }
}

struct Nobody;

impl<'de> Deserializer<'de> for Nobody {
    type Error = Names;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Names> {
        visitor.visit_str("nobody has this name")
    }
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        variants: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Names> {
        Err(Names::Variants(variants))
    }
    forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit unit_struct
        newtype_struct seq tuple tuple_struct map struct identifier ignored_any
    }
}
