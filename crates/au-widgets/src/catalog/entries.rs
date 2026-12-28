//! The one list of app data and actions, for the builder's pickers.

use std::collections::BTreeMap;

use au_contracts::widget::{ActionEntry, DataEntry, FieldKind, SettingField, WidgetCatalog};
use serde_json::{Value, json};

use super::AppData;
use super::topic;

/// The description of one action: name, label, the area of its `do:` permission, and its arguments.
pub(crate) struct ActionMeta {
    pub name: &'static str,
    pub label: &'static str,
    pub needs_area: &'static str,
    pub args: &'static [Arg],
}

pub(crate) fn action_meta(name: &str) -> Option<&'static ActionMeta> {
    ACTION_META.iter().find(|meta| meta.name == name)
}

/// Every topic value and its entry in the picker. `list` marks a value that is an array.
struct DataField {
    topic: &'static str,
    key: &'static str,
    label: &'static str,
    list: bool,
}

const DATA_FIELDS: &[DataField] = &[
    DataField {
        topic: "playing",
        key: "active",
        label: "Playing now",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "status",
        label: "Playback status",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "title",
        label: "Title",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "artist",
        label: "Artist",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "album",
        label: "Album",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "cover",
        label: "Cover",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "track",
        label: "Track",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "liked",
        label: "Liked",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "rating",
        label: "Rating",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "position",
        label: "Position",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "duration",
        label: "Duration",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "left",
        label: "Time left",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "progress",
        label: "Progress",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "format",
        label: "Format",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "source",
        label: "Source",
        list: false,
    },
    DataField {
        topic: "playing",
        key: "speed",
        label: "Speed",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "name",
        label: "Queue name",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "count",
        label: "Songs in the queue",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "left",
        label: "Songs left",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "leftTime",
        label: "Time left in the queue",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "shuffle",
        label: "Shuffle",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "repeat",
        label: "Repeat",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "currentKey",
        label: "Current queue entry",
        list: false,
    },
    DataField {
        topic: "queue",
        key: "next",
        label: "Next songs",
        list: true,
    },
    DataField {
        topic: "queue",
        key: "all",
        label: "All queues",
        list: true,
    },
    DataField {
        topic: "lyrics",
        key: "state",
        label: "Lyrics state",
        list: false,
    },
    DataField {
        topic: "lyrics",
        key: "line",
        label: "Current line",
        list: false,
    },
    DataField {
        topic: "lyrics",
        key: "next",
        label: "Next line",
        list: false,
    },
    DataField {
        topic: "lyrics",
        key: "translation",
        label: "Translation",
        list: false,
    },
    DataField {
        topic: "lyrics",
        key: "romanized",
        label: "Romanization",
        list: false,
    },
    DataField {
        topic: "lyrics",
        key: "lines",
        label: "Lines around the current one",
        list: true,
    },
    DataField {
        topic: "library",
        key: "tracks",
        label: "Songs",
        list: false,
    },
    DataField {
        topic: "library",
        key: "albums",
        label: "Albums",
        list: false,
    },
    DataField {
        topic: "library",
        key: "artists",
        label: "Artists",
        list: false,
    },
    DataField {
        topic: "library",
        key: "hours",
        label: "Listening hours",
        list: false,
    },
    DataField {
        topic: "stats",
        key: "today",
        label: "Minutes today",
        list: false,
    },
    DataField {
        topic: "stats",
        key: "week",
        label: "Minutes this week",
        list: false,
    },
    DataField {
        topic: "stats",
        key: "streak",
        label: "Day streak",
        list: false,
    },
    DataField {
        topic: "stats",
        key: "plays",
        label: "Plays",
        list: false,
    },
    DataField {
        topic: "stats",
        key: "topTracks",
        label: "Top songs",
        list: true,
    },
    DataField {
        topic: "stats",
        key: "topArtists",
        label: "Top artists",
        list: true,
    },
    DataField {
        topic: "stats",
        key: "topAlbums",
        label: "Top albums",
        list: true,
    },
    DataField {
        topic: "stats",
        key: "days",
        label: "Listening by day",
        list: true,
    },
    DataField {
        topic: "stats",
        key: "hours",
        label: "Listening by hour",
        list: true,
    },
    DataField {
        topic: "sources",
        key: "list",
        label: "Sources",
        list: true,
    },
    DataField {
        topic: "sources",
        key: "online",
        label: "Sources online",
        list: false,
    },
    DataField {
        topic: "sources",
        key: "problems",
        label: "Source problems",
        list: false,
    },
    DataField {
        topic: "downloads",
        key: "count",
        label: "Downloads",
        list: false,
    },
    DataField {
        topic: "downloads",
        key: "active",
        label: "Active downloads",
        list: false,
    },
    DataField {
        topic: "downloads",
        key: "progress",
        label: "Download progress",
        list: false,
    },
    DataField {
        topic: "downloads",
        key: "used",
        label: "Downloaded bytes",
        list: false,
    },
    DataField {
        topic: "sound",
        key: "volume",
        label: "Volume",
        list: false,
    },
    DataField {
        topic: "sound",
        key: "muted",
        label: "Muted",
        list: false,
    },
    DataField {
        topic: "sound",
        key: "output",
        label: "Output",
        list: false,
    },
    DataField {
        topic: "sound",
        key: "eq",
        label: "Equaliser",
        list: false,
    },
    DataField {
        topic: "sound",
        key: "crossfade",
        label: "Crossfade",
        list: false,
    },
    DataField {
        topic: "sound",
        key: "ambient",
        label: "Ambient sounds",
        list: true,
    },
    DataField {
        topic: "sound",
        key: "sleepLeft",
        label: "Sleep timer left",
        list: false,
    },
    DataField {
        topic: "system",
        key: "time",
        label: "Time",
        list: false,
    },
    DataField {
        topic: "system",
        key: "date",
        label: "Date",
        list: false,
    },
    DataField {
        topic: "system",
        key: "greeting",
        label: "Greeting",
        list: false,
    },
    DataField {
        topic: "system",
        key: "battery",
        label: "Battery",
        list: false,
    },
    DataField {
        topic: "system",
        key: "charging",
        label: "Charging",
        list: false,
    },
    DataField {
        topic: "system",
        key: "online",
        label: "Online",
        list: false,
    },
];

const TOPIC_NAMES: &[&str] = &[
    "playing",
    "queue",
    "lyrics",
    "library",
    "stats",
    "sources",
    "downloads",
    "sound",
    "system",
    "theme",
];

/// Everything a widget can show and do, with the current values as samples.
pub fn catalog(app: &dyn AppData) -> WidgetCatalog {
    let mut topics: BTreeMap<&'static str, Value> = BTreeMap::new();
    for &name in TOPIC_NAMES {
        if let Some(value) = topic(name, app) {
            topics.insert(name, value);
        }
    }
    let mut data = Vec::with_capacity(DATA_FIELDS.len() + 32);
    for field in DATA_FIELDS {
        let sample = topics
            .get(field.topic)
            .and_then(|value| value.get(field.key))
            .cloned()
            .unwrap_or(Value::Null);
        data.push(DataEntry {
            path: format!("{}.{}", field.topic, field.key),
            label: field.label.to_string(),
            list: field.list,
            sample,
        });
    }
    if let Some(Value::Object(tokens)) = topics.get("theme") {
        for (key, sample) in tokens {
            data.push(DataEntry {
                path: format!("theme.{key}"),
                label: format!("Theme: {key}"),
                list: false,
                sample: sample.clone(),
            });
        }
    }
    data.push(DataEntry {
        path: "config".to_string(),
        label: "Widget settings".to_string(),
        list: false,
        sample: json!({}),
    });
    data.push(DataEntry {
        path: "size.w".to_string(),
        label: "Tile width".to_string(),
        list: false,
        sample: json!(0.0),
    });
    data.push(DataEntry {
        path: "size.h".to_string(),
        label: "Tile height".to_string(),
        list: false,
        sample: json!(0.0),
    });
    let actions = ACTION_META
        .iter()
        .map(|meta| ActionEntry {
            name: meta.name.to_string(),
            label: meta.label.to_string(),
            args: meta.args.iter().map(|arg| arg.setting()).collect(),
            needs: au_contracts::widget::Permission::Do {
                area: meta.needs_area.to_string(),
            },
        })
        .collect();
    WidgetCatalog { data, actions }
}

#[derive(Clone, Copy)]
pub(crate) enum Arg {
    ToSeconds,
    BySeconds,
    ToVolume,
    ByVolume,
    ToSpeed,
    BySpeed,
    ToPitch,
    ByPitch,
    Track,
    Album,
    Artist,
    Playlist,
    Folder,
    Mix,
    Liked,
    List,
    Start,
    AtSeconds,
    Shuffle,
    QueueItem,
    QueueTo,
    ShuffleTo,
    RepeatTo,
    LikeOn,
    Stars,
    Source,
    EqProfile,
    Device,
    AmbientSound,
    AmbientVolume,
    SleepMinutes,
    CrossfadeMs,
    LyricsLayer,
    LyricsOn,
    PresetTo,
    ThemeTo,
    Page,
    RouteId,
    RouteText,
    CommandId,
    Url,
}

impl Arg {
    fn setting(self) -> SettingField {
        match self {
            Arg::ToSeconds => number("to", "To (seconds)", 0.0, 86_400.0, 1.0, Value::Null),
            Arg::BySeconds => number("by", "By (seconds)", -3600.0, 3600.0, 1.0, Value::Null),
            Arg::ToVolume => number("to", "To (0 to 1)", 0.0, 1.0, 0.05, Value::Null),
            Arg::ByVolume => number("by", "By", -1.0, 1.0, 0.05, Value::Null),
            Arg::ToSpeed => number("to", "To (0.5 to 2)", 0.5, 2.0, 0.05, Value::Null),
            Arg::BySpeed => number("by", "By", -1.5, 1.5, 0.05, Value::Null),
            Arg::ToPitch => number("to", "To (semitones)", -12.0, 12.0, 1.0, Value::Null),
            Arg::ByPitch => number("by", "By (semitones)", -24.0, 24.0, 1.0, Value::Null),
            Arg::Track => number(
                "track",
                "Track (the playing song if empty)",
                1.0,
                1.0e15,
                1.0,
                Value::Null,
            ),
            Arg::Album => picker("album", "Album", FieldKind::Album),
            Arg::Artist => picker("artist", "Artist", FieldKind::Artist),
            Arg::Playlist => picker("playlist", "Playlist", FieldKind::Playlist),
            Arg::Folder => text("folder", "Folder", 1024, ""),
            Arg::Mix => picker("mix", "Mix", FieldKind::Mix),
            Arg::Liked => toggle("liked", "Liked songs", false),
            Arg::List => text("list", "Data list", 120, ""),
            Arg::Start => number("start", "Start at (0 is the first song)", 0.0, 1.0e9, 1.0, Value::Null),
            Arg::AtSeconds => number(
                "at",
                "Bookmark (seconds, single song)",
                0.0,
                86_400.0,
                0.001,
                Value::Null,
            ),
            Arg::Shuffle => toggle("shuffle", "Shuffle", false),
            Arg::QueueItem => number("item", "Queue entry", 0.0, f64::from(u32::MAX), 1.0, Value::Null),
            Arg::QueueTo => number("to", "Queue", 1.0, 1.0e15, 1.0, Value::Null),
            Arg::ShuffleTo => choice("to", "Mode", &["off", "tracks", "albums", "smart"], "off"),
            Arg::RepeatTo => choice("to", "Mode", &["off", "all", "one"], "off"),
            Arg::LikeOn => toggle("on", "Like (empty toggles)", true),
            Arg::Stars => number("stars", "Stars", 0.0, 5.0, 1.0, json!(5)),
            Arg::Source => picker("source", "Source", FieldKind::Source),
            Arg::EqProfile => text("profile", "Profile (empty for none)", 120, ""),
            Arg::Device => text("device", "Output device (empty for the system)", 200, ""),
            Arg::AmbientSound => choice(
                "sound",
                "Sound",
                &["rain", "brown-noise", "vinyl", "cafe", "fire", "wind", "train", "waves"],
                "rain",
            ),
            Arg::AmbientVolume => number("volume", "Volume (0 to 1)", 0.0, 1.0, 0.05, json!(0.5)),
            Arg::SleepMinutes => number("minutes", "Minutes (0 for off)", 0.0, 1440.0, 1.0, json!(30)),
            Arg::CrossfadeMs => number("ms", "Milliseconds", 0.0, 12_000.0, 100.0, json!(4000)),
            Arg::LyricsLayer => choice(
                "layer",
                "Layer",
                &["reading", "romanized", "translation"],
                "translation",
            ),
            Arg::LyricsOn => toggle("on", "On", true),
            Arg::PresetTo => text("to", "Preset or next", 120, "next"),
            Arg::ThemeTo => choice(
                "to",
                "Mode or next",
                &["next", "system", "light", "dark", "amoled"],
                "next",
            ),
            Arg::Page => picker("page", "Page", FieldKind::Page),
            Arg::RouteId => number("id", "Id", -1.0e15, 1.0e15, 1.0, Value::Null),
            Arg::RouteText => text("text", "Text", 500, ""),
            Arg::CommandId => text("id", "Command", 120, ""),
            Arg::Url => text("url", "Address", 2048, ""),
        }
    }
}

fn text(key: &str, label: &str, max: u16, default: &str) -> SettingField {
    SettingField {
        key: key.to_string(),
        label: label.to_string(),
        kind: FieldKind::Text { max },
        default: json!(default),
    }
}

fn number(key: &str, label: &str, min: f64, max: f64, step: f64, default: Value) -> SettingField {
    SettingField {
        key: key.to_string(),
        label: label.to_string(),
        kind: FieldKind::Number { min, max, step },
        default,
    }
}

fn toggle(key: &str, label: &str, default: bool) -> SettingField {
    SettingField {
        key: key.to_string(),
        label: label.to_string(),
        kind: FieldKind::Toggle,
        default: json!(default),
    }
}

fn choice(key: &str, label: &str, options: &[&str], default: &str) -> SettingField {
    SettingField {
        key: key.to_string(),
        label: label.to_string(),
        kind: FieldKind::Choice {
            options: options.iter().map(|option| (*option).to_string()).collect(),
        },
        default: json!(default),
    }
}

fn picker(key: &str, label: &str, kind: FieldKind) -> SettingField {
    SettingField {
        key: key.to_string(),
        label: label.to_string(),
        kind,
        default: Value::Null,
    }
}

const NO_ARGS: &[Arg] = &[];
const TARGET_ARGS: &[Arg] = &[
    Arg::Track,
    Arg::Album,
    Arg::Artist,
    Arg::Playlist,
    Arg::Folder,
    Arg::Mix,
    Arg::Liked,
    Arg::List,
];
const PLAY_ARGS: &[Arg] = &[
    Arg::Track,
    Arg::Album,
    Arg::Artist,
    Arg::Playlist,
    Arg::Folder,
    Arg::Mix,
    Arg::Liked,
    Arg::List,
    Arg::Start,
    Arg::AtSeconds,
    Arg::Shuffle,
];
const RELATIVE_ARGS: &[Arg] = &[Arg::ToSeconds, Arg::BySeconds];
const VOLUME_ARGS: &[Arg] = &[Arg::ToVolume, Arg::ByVolume];
const SPEED_ARGS: &[Arg] = &[Arg::ToSpeed, Arg::BySpeed];
const PITCH_ARGS: &[Arg] = &[Arg::ToPitch, Arg::ByPitch];
const LIKE_ARGS: &[Arg] = &[Arg::Track, Arg::LikeOn];
const RATE_ARGS: &[Arg] = &[Arg::Track, Arg::Stars];
const BOOKMARK_ARGS: &[Arg] = &[Arg::Track];
const PLAYLIST_ARGS: &[Arg] = &[Arg::Track, Arg::Playlist];
const SOURCE_ARGS: &[Arg] = &[Arg::Source];
const EQ_ARGS: &[Arg] = &[Arg::EqProfile];
const DEVICE_ARGS: &[Arg] = &[Arg::Device];
const AMBIENT_ARGS: &[Arg] = &[Arg::AmbientSound, Arg::AmbientVolume];
const SLEEP_ARGS: &[Arg] = &[Arg::SleepMinutes];
const CROSSFADE_ARGS: &[Arg] = &[Arg::CrossfadeMs];
const LAYER_ARGS: &[Arg] = &[Arg::LyricsLayer, Arg::LyricsOn];
const PRESET_ARGS: &[Arg] = &[Arg::PresetTo];
const THEME_ARGS: &[Arg] = &[Arg::ThemeTo];
const OPEN_ARGS: &[Arg] = &[Arg::Page, Arg::RouteId, Arg::RouteText];
const COMMAND_ARGS: &[Arg] = &[Arg::CommandId];
const URL_ARGS: &[Arg] = &[Arg::Url];

static ACTION_META: &[ActionMeta] = &[
    ActionMeta {
        name: "playback.toggle",
        label: "Play or pause",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "playback.play",
        label: "Play",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "playback.pause",
        label: "Pause",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "playback.next",
        label: "Next song",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "playback.previous",
        label: "Previous song",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "playback.stop",
        label: "Stop",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "playback.seek",
        label: "Seek",
        needs_area: "playback",
        args: RELATIVE_ARGS,
    },
    ActionMeta {
        name: "playback.volume",
        label: "Volume",
        needs_area: "playback",
        args: VOLUME_ARGS,
    },
    ActionMeta {
        name: "playback.speed",
        label: "Playback speed",
        needs_area: "playback",
        args: SPEED_ARGS,
    },
    ActionMeta {
        name: "playback.pitch",
        label: "Pitch",
        needs_area: "playback",
        args: PITCH_ARGS,
    },
    ActionMeta {
        name: "queue.play",
        label: "Play now",
        needs_area: "queue",
        args: PLAY_ARGS,
    },
    ActionMeta {
        name: "queue.playNext",
        label: "Play next",
        needs_area: "queue",
        args: TARGET_ARGS,
    },
    ActionMeta {
        name: "queue.add",
        label: "Add to queue",
        needs_area: "queue",
        args: TARGET_ARGS,
    },
    ActionMeta {
        name: "queue.jump",
        label: "Jump to queue entry",
        needs_area: "queue",
        args: &[Arg::QueueItem],
    },
    ActionMeta {
        name: "queue.switch",
        label: "Switch queue",
        needs_area: "queue",
        args: &[Arg::QueueTo],
    },
    ActionMeta {
        name: "queue.shuffle",
        label: "Shuffle",
        needs_area: "queue",
        args: &[Arg::ShuffleTo],
    },
    ActionMeta {
        name: "queue.repeat",
        label: "Repeat",
        needs_area: "queue",
        args: &[Arg::RepeatTo],
    },
    ActionMeta {
        name: "track.like",
        label: "Like or unlike",
        needs_area: "library",
        args: LIKE_ARGS,
    },
    ActionMeta {
        name: "track.rate",
        label: "Rate",
        needs_area: "library",
        args: RATE_ARGS,
    },
    ActionMeta {
        name: "track.bookmark",
        label: "Bookmark this place",
        needs_area: "library",
        args: BOOKMARK_ARGS,
    },
    ActionMeta {
        name: "playlist.add",
        label: "Add to playlist",
        needs_area: "library",
        args: PLAYLIST_ARGS,
    },
    ActionMeta {
        name: "downloads.add",
        label: "Download",
        needs_area: "library",
        args: TARGET_ARGS,
    },
    ActionMeta {
        name: "sources.rescan",
        label: "Rescan source",
        needs_area: "library",
        args: SOURCE_ARGS,
    },
    ActionMeta {
        name: "sound.eq",
        label: "Equaliser profile",
        needs_area: "sound",
        args: EQ_ARGS,
    },
    ActionMeta {
        name: "sound.output",
        label: "Output device",
        needs_area: "sound",
        args: DEVICE_ARGS,
    },
    ActionMeta {
        name: "sound.ambient",
        label: "Ambient sound",
        needs_area: "sound",
        args: AMBIENT_ARGS,
    },
    ActionMeta {
        name: "sound.sleep",
        label: "Sleep timer",
        needs_area: "sound",
        args: SLEEP_ARGS,
    },
    ActionMeta {
        name: "sound.crossfade",
        label: "Crossfade",
        needs_area: "sound",
        args: CROSSFADE_ARGS,
    },
    ActionMeta {
        name: "lyrics.translate",
        label: "Translate lyrics",
        needs_area: "playback",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "lyrics.layer",
        label: "Lyrics layer",
        needs_area: "playback",
        args: LAYER_ARGS,
    },
    ActionMeta {
        name: "home.preset",
        label: "Home preset",
        needs_area: "app",
        args: PRESET_ARGS,
    },
    ActionMeta {
        name: "home.hideTiles",
        label: "Hide tiles",
        needs_area: "app",
        args: NO_ARGS,
    },
    ActionMeta {
        name: "theme.mode",
        label: "Theme mode",
        needs_area: "app",
        args: THEME_ARGS,
    },
    ActionMeta {
        name: "app.open",
        label: "Open page",
        needs_area: "app",
        args: OPEN_ARGS,
    },
    ActionMeta {
        name: "app.command",
        label: "Command",
        needs_area: "app",
        args: COMMAND_ARGS,
    },
    ActionMeta {
        name: "web.open",
        label: "Open link",
        needs_area: "app",
        args: URL_ARGS,
    },
];
