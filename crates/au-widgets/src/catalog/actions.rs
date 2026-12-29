//! What an action of a tile or a block asks the app or a screen to do.

use std::fmt;

use au_contracts::audio::AmbientLayer;
use au_contracts::engine::{
    DownloadIntent, HomeIntent, Intent, LibraryIntent, LyricsIntent, MixKind, PlayTarget, PlaybackIntent,
    PlaylistIntent, QueueIntent, RepeatMode, ShuffleMode, SleepMode, SourceIntent, Start, ThemeIntent, UiRequest,
};
use au_contracts::home::Action;
use au_contracts::ids::{PlaylistId, PresetId, QueueId, TrackId};
use au_contracts::lyrics::LyricLayers;
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::Private;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::Permission;
use serde_json::{Map, Value};

use super::entries::action_meta;
use super::lists::DataSpec;
use super::{AppData, json_id, source_id};

const TARGET_KEYS: &[&str] = &["track", "album", "artist", "playlist", "folder", "mix", "liked", "list"];
const PLAY_KEYS: &[&str] = &[
    "track", "album", "artist", "playlist", "folder", "mix", "liked", "list", "start", "shuffle", "at",
];

/// Why an action did nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionError {
    /// No action of the contract has this name.
    UnknownAction,
    /// One argument is not one the action takes.
    UnknownArgument,
    /// A required argument is absent.
    MissingArgument(&'static str),
    /// An argument has a value the action cannot use. The text names the argument, never its value.
    InvalidArgument(&'static str),
    /// None of the ways to name songs (`track`, `album`, `artist`, `playlist`, `folder`, `mix`, `liked`, `list`)
    /// was given.
    MissingTarget,
    /// More than one way to name songs was given.
    MultipleTargets,
    /// The action needs the playing song and nothing plays.
    NoPlayingTrack,
    /// There is no home preset to apply or move on from.
    NoPreset,
    /// A `list` argument still holds the name of a data list instead of its resolved specification.
    UnresolvedList,
}

impl fmt::Display for ActionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAction => f.write_str("there is no such action"),
            Self::UnknownArgument => f.write_str("the action takes no such argument"),
            Self::MissingArgument(name) => write!(f, "the action needs the argument \"{name}\""),
            Self::InvalidArgument(name) => write!(f, "the action cannot use \"{name}\" as given"),
            Self::MissingTarget => {
                f.write_str("the action needs one of track, album, artist, playlist, folder, mix, liked or list")
            }
            Self::MultipleTargets => {
                f.write_str("the action takes only one of track, album, artist, playlist, folder, mix, liked or list")
            }
            Self::NoPlayingTrack => f.write_str("nothing is playing"),
            Self::NoPreset => f.write_str("there is no home preset"),
            Self::UnresolvedList => f.write_str("a data list must be resolved before the action runs"),
        }
    }
}

impl std::error::Error for ActionError {}

/// Where an action goes: the engine, or a screen through a [`UiRequest`].
// The intent carries a saved skin, like the engine's own `Intent`, so it is the larger variant.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub enum Resolved {
    Intent(Intent),
    Screen(UiRequest),
}

/// The permission an action needs, from the Actions table of `07-widgets.md`.
///
/// `app.command` reports `do:app` here because the command it names is only known to the shell, which checks the
/// command's own area as well.
pub fn needs(action: &Action) -> Permission {
    let area = action_meta(&action.name).map_or("unknown", |meta| meta.needs_area);
    Permission::Do { area: area.to_string() }
}

fn intent(intent: Intent) -> Result<Resolved, ActionError> {
    Ok(Resolved::Intent(intent))
}

/// Turns an action into the intent or screen request that carries it out.
pub fn resolve(action: &Action, app: &dyn AppData) -> Result<Resolved, ActionError> {
    let args = match &action.args {
        Value::Object(args) => args,
        _ => return Err(ActionError::InvalidArgument("args")),
    };
    match action.name.as_str() {
        "playback.toggle" => {
            check_unknown(args, &[])?;
            intent(Intent::Playback(PlaybackIntent::Toggle))
        }
        "playback.play" => {
            check_unknown(args, &[])?;
            intent(Intent::Playback(PlaybackIntent::Play))
        }
        "playback.pause" => {
            check_unknown(args, &[])?;
            intent(Intent::Playback(PlaybackIntent::Pause))
        }
        "playback.next" => {
            check_unknown(args, &[])?;
            intent(Intent::Playback(PlaybackIntent::Next))
        }
        "playback.previous" => {
            check_unknown(args, &[])?;
            intent(Intent::Playback(PlaybackIntent::Previous))
        }
        "playback.stop" => {
            check_unknown(args, &[])?;
            intent(Intent::Playback(PlaybackIntent::Stop))
        }
        "playback.seek" => {
            check_unknown(args, &["to", "by"])?;
            let (to, by) = to_or_by(args)?;
            let playback = app.slices().playback.borrow().clone();
            if let Some(seconds) = to {
                if seconds < 0.0 {
                    return Err(ActionError::InvalidArgument("to"));
                }
                let ms = (seconds * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32;
                intent(Intent::Playback(PlaybackIntent::SeekTo {
                    ms,
                    play: playback.play,
                    sequence: 0,
                }))
            } else if let Some(seconds) = by {
                let delta_ms = (seconds * 1000.0)
                    .round()
                    .clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32;
                intent(Intent::Playback(PlaybackIntent::SeekBy { delta_ms }))
            } else {
                Err(ActionError::MissingArgument("to"))
            }
        }
        "playback.volume" => {
            check_unknown(args, &["to", "by"])?;
            let (to, by) = to_or_by(args)?;
            let current = f64::from(app.slices().playback.borrow().dsp.volume);
            let value = apply_relative(current, to, by, 0.0, 1.0, "to")?;
            intent(Intent::Playback(PlaybackIntent::SetVolume { value }))
        }
        "playback.speed" => {
            check_unknown(args, &["to", "by"])?;
            let (to, by) = to_or_by(args)?;
            let current = f64::from(app.slices().playback.borrow().dsp.speed);
            let value = apply_relative(current, to, by, 0.5, 2.0, "to")?;
            intent(Intent::Playback(PlaybackIntent::SetSpeed { value }))
        }
        "playback.pitch" => {
            check_unknown(args, &["to", "by"])?;
            let (to, by) = to_or_by(args)?;
            let current = f64::from(app.slices().playback.borrow().dsp.pitch_semitones);
            let value = apply_relative(current, to, by, -12.0, 12.0, "to")?;
            intent(Intent::Playback(PlaybackIntent::SetPitch { semitones: value }))
        }
        "queue.play" => {
            check_unknown(args, PLAY_KEYS)?;
            let what = parse_target(args, app)?;
            let start = parse_start(args, &what)?;
            let shuffle = parse_shuffle(args)?;
            intent(Intent::Queue(QueueIntent::Play { what, start, shuffle }))
        }
        "queue.playNext" => {
            check_unknown(args, TARGET_KEYS)?;
            let what = parse_target(args, app)?;
            intent(Intent::Queue(QueueIntent::PlayNext { what }))
        }
        "queue.add" => {
            check_unknown(args, TARGET_KEYS)?;
            let what = parse_target(args, app)?;
            intent(Intent::Queue(QueueIntent::Append { what }))
        }
        "queue.jump" => {
            check_unknown(args, &["item"])?;
            let item = required_u32(args, "item")?;
            let queue = app.slices().queue.borrow().active;
            intent(Intent::Queue(QueueIntent::JumpTo { queue, ordinal: item }))
        }
        "queue.switch" => {
            check_unknown(args, &["to"])?;
            let queue = required_id(args, "to")?;
            intent(Intent::Queue(QueueIntent::Switch { queue: QueueId(queue) }))
        }
        "queue.shuffle" => {
            check_unknown(args, &["to"])?;
            let text = required_str(args, "to")?;
            let mode = match text.as_str() {
                "off" => ShuffleMode::Off,
                "tracks" => ShuffleMode::Tracks,
                "albums" => ShuffleMode::Albums,
                "smart" => ShuffleMode::Smart,
                _ => return Err(ActionError::InvalidArgument("to")),
            };
            intent(Intent::Queue(QueueIntent::SetShuffle { mode }))
        }
        "queue.repeat" => {
            check_unknown(args, &["to"])?;
            let text = required_str(args, "to")?;
            let mode = match text.as_str() {
                "off" => RepeatMode::Off,
                "all" => RepeatMode::All,
                "one" => RepeatMode::One,
                _ => return Err(ActionError::InvalidArgument("to")),
            };
            intent(Intent::Queue(QueueIntent::SetRepeat { mode }))
        }
        "track.like" => {
            check_unknown(args, &["track", "on"])?;
            let playback = app.slices().playback.borrow().clone();
            let current = playback.track.as_ref().map(|track| track.id);
            let track = optional_id(args, "track")?
                .map(TrackId)
                .or(current)
                .ok_or(ActionError::NoPlayingTrack)?;
            let on = match optional_bool(args, "on")? {
                Some(on) => on,
                None if Some(track) == current => !playback.track.as_ref().is_some_and(|track| track.state.liked),
                None => true,
            };
            intent(Intent::Library(LibraryIntent::SetLiked {
                what: PlayTarget::Tracks(vec![track]),
                on,
            }))
        }
        "track.rate" => {
            check_unknown(args, &["track", "stars"])?;
            let current = app.slices().playback.borrow().track.as_ref().map(|track| track.id);
            let track = optional_id(args, "track")?
                .map(TrackId)
                .or(current)
                .ok_or(ActionError::NoPlayingTrack)?;
            let stars = required_u32(args, "stars")?;
            if stars > 5 {
                return Err(ActionError::InvalidArgument("stars"));
            }
            let rating = (stars != 0).then_some(stars as u8);
            intent(Intent::Library(LibraryIntent::SetRating {
                what: PlayTarget::Tracks(vec![track]),
                rating,
            }))
        }
        "track.bookmark" => {
            check_unknown(args, &["track"])?;
            let playback = app.slices().playback.borrow().clone();
            let current = playback.track.as_ref().map(|track| track.id);
            let track = optional_id(args, "track")?
                .map(TrackId)
                .or(current)
                .ok_or(ActionError::NoPlayingTrack)?;
            let start_ms = if Some(track) == current {
                playback.position_at(app.mono_ms())
            } else {
                0
            };
            intent(Intent::Library(LibraryIntent::AddBookmark {
                track,
                start_ms,
                end_ms: None,
                label: String::new(),
                note: String::new(),
            }))
        }
        "playlist.add" => {
            check_unknown(args, &["track", "playlist"])?;
            let current = app.slices().playback.borrow().track.as_ref().map(|track| track.id);
            let track = optional_id(args, "track")?
                .map(TrackId)
                .or(current)
                .ok_or(ActionError::NoPlayingTrack)?;
            let playlist = required_id(args, "playlist")?;
            intent(Intent::Playlist(PlaylistIntent::Add {
                id: PlaylistId(playlist),
                what: PlayTarget::Tracks(vec![track]),
            }))
        }
        "downloads.add" => {
            check_unknown(args, TARGET_KEYS)?;
            let what = parse_target(args, app)?;
            let quality = app.slices().settings.borrow().downloads_quality();
            intent(Intent::Download(DownloadIntent::Add { what, quality }))
        }
        "sources.rescan" => {
            check_unknown(args, &["source"])?;
            let raw = required_value(args, "source")?;
            let id = source_id(raw, app).ok_or(ActionError::InvalidArgument("source"))?;
            intent(Intent::Source(SourceIntent::Rescan { id, full: false }))
        }
        "sound.eq" => {
            check_unknown(args, &["profile"])?;
            let raw = args.get("profile").ok_or(ActionError::MissingArgument("profile"))?;
            let curve = if raw.is_null() {
                None
            } else if let Some(text) = raw.as_str() {
                let text = text.trim();
                if text.is_empty() || text == "off" || text == "none" {
                    None
                } else {
                    let sound = app.slices().sound.borrow().clone();
                    let found = if let Ok(id) = text.parse::<i64>() {
                        sound.eq_profiles.iter().find(|profile| profile.id.0 == id)
                    } else {
                        sound.eq_profiles.iter().find(|profile| profile.name == text)
                    };
                    Some(found.ok_or(ActionError::InvalidArgument("profile"))?.curve.clone())
                }
            } else if let Some(id) = json_id(raw) {
                let sound = app.slices().sound.borrow().clone();
                let found = sound
                    .eq_profiles
                    .iter()
                    .find(|profile| profile.id.0 == id)
                    .ok_or(ActionError::InvalidArgument("profile"))?;
                Some(found.curve.clone())
            } else {
                return Err(ActionError::InvalidArgument("profile"));
            };
            intent(Intent::Playback(PlaybackIntent::SetEq { curve }))
        }
        "sound.output" => {
            check_unknown(args, &["device"])?;
            let raw = args.get("device").ok_or(ActionError::MissingArgument("device"))?;
            let device = if raw.is_null() {
                None
            } else if let Some(text) = raw.as_str() {
                (!text.is_empty()).then(|| text.to_string())
            } else {
                return Err(ActionError::InvalidArgument("device"));
            };
            intent(Intent::Playback(PlaybackIntent::SelectOutput { device }))
        }
        "sound.ambient" => {
            check_unknown(args, &["sound", "volume"])?;
            let sound = required_str(args, "sound")?;
            if sound.is_empty() {
                return Err(ActionError::InvalidArgument("sound"));
            }
            let volume = required_number(args, "volume")?;
            if !(0.0..=1.0).contains(&volume) {
                return Err(ActionError::InvalidArgument("volume"));
            }
            let mut layers = app.slices().playback.borrow().ambient.clone();
            let volume = volume as f32;
            if volume == 0.0 {
                layers.retain(|layer| layer.sound != sound);
            } else if let Some(layer) = layers.iter_mut().find(|layer| layer.sound == sound) {
                layer.volume = volume;
            } else {
                layers.push(AmbientLayer { sound, volume });
            }
            intent(Intent::Playback(PlaybackIntent::SetAmbient { layers }))
        }
        "sound.sleep" => {
            check_unknown(args, &["minutes"])?;
            let minutes = required_u32(args, "minutes")?;
            let mode = if minutes == 0 {
                SleepMode::Off
            } else {
                SleepMode::After { minutes }
            };
            intent(Intent::Playback(PlaybackIntent::Sleep { mode }))
        }
        "sound.crossfade" => {
            check_unknown(args, &["ms"])?;
            let ms = required_u32(args, "ms")?;
            if ms > 12_000 {
                return Err(ActionError::InvalidArgument("ms"));
            }
            intent(Intent::Playback(PlaybackIntent::SetCrossfade { ms }))
        }
        "lyrics.translate" => {
            check_unknown(args, &[])?;
            intent(Intent::Lyrics(LyricsIntent::Translate))
        }
        "lyrics.layer" => {
            check_unknown(args, &["layer", "on"])?;
            let layer = required_str(args, "layer")?;
            let on = required_bool(args, "on")?;
            let mut layers: LyricLayers = app.slices().lyrics.borrow().layers;
            match layer.as_str() {
                "reading" => layers.reading = on,
                "romanized" => layers.romanized = on,
                "translation" => layers.translation = on,
                _ => return Err(ActionError::InvalidArgument("layer")),
            }
            intent(Intent::Lyrics(LyricsIntent::SetLayers { layers }))
        }
        "home.preset" => {
            check_unknown(args, &["to"])?;
            let raw = required_value(args, "to")?;
            let preset = preset_arg(raw, app)?;
            intent(Intent::Home(HomeIntent::Apply { preset }))
        }
        "home.hideTiles" => {
            check_unknown(args, &[])?;
            Ok(Resolved::Screen(UiRequest::Command {
                id: "home.hideTiles".to_string(),
                grants: action.grants.clone(),
            }))
        }
        "theme.mode" => {
            check_unknown(args, &["to"])?;
            let raw = required_value(args, "to")?;
            let mode = theme_arg(raw, app)?;
            intent(Intent::Theme(ThemeIntent::SetMode { mode }))
        }
        "app.open" => {
            check_unknown(args, &["page", "id", "text"])?;
            let page = optional_str(args, "page")?.filter(|page| !page.is_empty());
            let route_id = match value(args, "id") {
                Some(raw) => Some(json_id(raw).ok_or(ActionError::InvalidArgument("id"))?),
                None => None,
            };
            let text = optional_str(args, "text")?.filter(|text| !text.is_empty());
            if let Some(page) = page {
                let kind: RouteKind =
                    serde_json::from_value(Value::String(page)).map_err(|_| ActionError::InvalidArgument("page"))?;
                Ok(Resolved::Screen(UiRequest::Open {
                    route: Route {
                        kind,
                        id: route_id,
                        text,
                    },
                }))
            } else if route_id.is_some() || text.is_some() {
                Err(ActionError::InvalidArgument("page"))
            } else {
                Ok(Resolved::Screen(UiRequest::Raise))
            }
        }
        "app.command" => {
            check_unknown(args, &["id"])?;
            let id = required_str(args, "id")?;
            if id.is_empty() {
                return Err(ActionError::InvalidArgument("id"));
            }
            Ok(Resolved::Screen(UiRequest::Command {
                id,
                grants: action.grants.clone(),
            }))
        }
        "web.open" => {
            check_unknown(args, &["url"])?;
            let url = required_str(args, "url")?;
            if url.is_empty() {
                return Err(ActionError::InvalidArgument("url"));
            }
            Ok(Resolved::Screen(UiRequest::Browse {
                url: Private::new(url),
                ask: true,
            }))
        }
        _ => Err(ActionError::UnknownAction),
    }
}

fn check_unknown(args: &Map<String, Value>, allowed: &[&str]) -> Result<(), ActionError> {
    if args.keys().any(|key| !allowed.contains(&key.as_str())) {
        return Err(ActionError::UnknownArgument);
    }
    Ok(())
}

fn value<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    args.get(key).filter(|value| !value.is_null())
}

fn required_value<'a>(args: &'a Map<String, Value>, key: &'static str) -> Result<&'a Value, ActionError> {
    value(args, key).ok_or(ActionError::MissingArgument(key))
}

fn optional_bool(args: &Map<String, Value>, key: &'static str) -> Result<Option<bool>, ActionError> {
    match value(args, key) {
        None => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(ActionError::InvalidArgument(key)),
    }
}

fn required_bool(args: &Map<String, Value>, key: &'static str) -> Result<bool, ActionError> {
    optional_bool(args, key)?.ok_or(ActionError::MissingArgument(key))
}

fn optional_str(args: &Map<String, Value>, key: &'static str) -> Result<Option<String>, ActionError> {
    match value(args, key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(ActionError::InvalidArgument(key)),
    }
}

fn required_str(args: &Map<String, Value>, key: &'static str) -> Result<String, ActionError> {
    optional_str(args, key)?.ok_or(ActionError::MissingArgument(key))
}

fn optional_number(args: &Map<String, Value>, key: &'static str) -> Result<Option<f64>, ActionError> {
    match value(args, key) {
        None => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|number| number.is_finite())
            .map(Some)
            .ok_or(ActionError::InvalidArgument(key)),
        Some(_) => Err(ActionError::InvalidArgument(key)),
    }
}

fn required_number(args: &Map<String, Value>, key: &'static str) -> Result<f64, ActionError> {
    optional_number(args, key)?.ok_or(ActionError::MissingArgument(key))
}

fn as_u32(value: &Value, key: &'static str) -> Result<u32, ActionError> {
    let number = value
        .as_f64()
        .filter(|number| {
            number.is_finite() && number.fract() == 0.0 && *number >= 0.0 && *number <= f64::from(u32::MAX)
        })
        .ok_or(ActionError::InvalidArgument(key))?;
    Ok(number as u32)
}

fn required_u32(args: &Map<String, Value>, key: &'static str) -> Result<u32, ActionError> {
    as_u32(required_value(args, key)?, key)
}

fn optional_id(args: &Map<String, Value>, key: &'static str) -> Result<Option<i64>, ActionError> {
    match value(args, key) {
        None => Ok(None),
        Some(raw) => json_id(raw).map(Some).ok_or(ActionError::InvalidArgument(key)),
    }
}

fn required_id(args: &Map<String, Value>, key: &'static str) -> Result<i64, ActionError> {
    optional_id(args, key)?.ok_or(ActionError::MissingArgument(key))
}

fn to_or_by(args: &Map<String, Value>) -> Result<(Option<f64>, Option<f64>), ActionError> {
    let to = optional_number(args, "to")?;
    let by = optional_number(args, "by")?;
    match (to, by) {
        (Some(_), Some(_)) => Err(ActionError::InvalidArgument("to")),
        (None, None) => Err(ActionError::MissingArgument("to")),
        pair => Ok(pair),
    }
}

fn apply_relative(
    current: f64,
    to: Option<f64>,
    by: Option<f64>,
    low: f64,
    high: f64,
    key: &'static str,
) -> Result<f32, ActionError> {
    if let Some(to) = to {
        if !(low..=high).contains(&to) {
            return Err(ActionError::InvalidArgument(key));
        }
        Ok(to as f32)
    } else if let Some(by) = by {
        Ok((current + by).clamp(low, high) as f32)
    } else {
        Err(ActionError::InvalidArgument(key))
    }
}

fn parse_target(args: &Map<String, Value>, app: &dyn AppData) -> Result<PlayTarget, ActionError> {
    let liked = optional_bool(args, "liked")?.unwrap_or(false);
    let count = [
        value(args, "track").is_some(),
        value(args, "album").is_some(),
        value(args, "artist").is_some(),
        value(args, "playlist").is_some(),
        value(args, "folder").is_some(),
        value(args, "mix").is_some(),
        liked,
        value(args, "list").is_some(),
    ]
    .into_iter()
    .filter(|present| *present)
    .count();
    match count {
        0 => return Err(ActionError::MissingTarget),
        1 => {}
        _ => return Err(ActionError::MultipleTargets),
    }
    if let Some(raw) = value(args, "track") {
        let mut ids = Vec::new();
        match raw {
            Value::Array(items) => {
                for item in items {
                    ids.push(TrackId(json_id(item).ok_or(ActionError::InvalidArgument("track"))?));
                }
            }
            _ => ids.push(TrackId(json_id(raw).ok_or(ActionError::InvalidArgument("track"))?)),
        }
        if ids.is_empty() {
            return Err(ActionError::InvalidArgument("track"));
        }
        return Ok(PlayTarget::Tracks(ids));
    }
    if let Some(raw) = value(args, "album") {
        let id = json_id(raw).ok_or(ActionError::InvalidArgument("album"))?;
        return Ok(PlayTarget::Album(au_contracts::ids::AlbumId(id)));
    }
    if let Some(raw) = value(args, "artist") {
        let id = json_id(raw).ok_or(ActionError::InvalidArgument("artist"))?;
        return Ok(PlayTarget::Artist(au_contracts::ids::ArtistId(id)));
    }
    if let Some(raw) = value(args, "playlist") {
        let id = json_id(raw).ok_or(ActionError::InvalidArgument("playlist"))?;
        return Ok(PlayTarget::Playlist(PlaylistId(id)));
    }
    if let Some(raw) = value(args, "folder") {
        return folder_target(raw, app);
    }
    if let Some(raw) = value(args, "mix") {
        return mix_target(raw);
    }
    if liked {
        return Ok(PlayTarget::Liked);
    }
    if let Some(raw) = value(args, "list") {
        return list_target(raw);
    }
    Err(ActionError::MissingTarget)
}

fn folder_target(raw: &Value, app: &dyn AppData) -> Result<PlayTarget, ActionError> {
    match raw {
        Value::Object(fields) => {
            let source_value = fields.get("source").ok_or(ActionError::InvalidArgument("folder"))?;
            let source = source_id(source_value, app).ok_or(ActionError::InvalidArgument("folder"))?;
            let path = fields
                .get("path")
                .and_then(Value::as_str)
                .ok_or(ActionError::InvalidArgument("folder"))?;
            Ok(PlayTarget::Folder {
                source,
                path: path.to_string(),
            })
        }
        Value::String(path) => {
            let source = {
                let sources = app.slices().sources.borrow();
                sources
                    .sources
                    .iter()
                    .find(|source| source.config.enabled)
                    .map(|source| source.config.id)
            }
            .ok_or(ActionError::InvalidArgument("folder"))?;
            Ok(PlayTarget::Folder {
                source,
                path: path.clone(),
            })
        }
        _ => Err(ActionError::InvalidArgument("folder")),
    }
}

fn mix_target(raw: &Value) -> Result<PlayTarget, ActionError> {
    let kind = match raw {
        Value::String(text) => match text.as_str() {
            "forYou" => MixKind::ForYou,
            "mostPlayed" => MixKind::MostPlayed,
            "forgottenFavorites" => MixKind::ForgottenFavorites,
            "recentlyAdded" => MixKind::RecentlyAdded,
            "onThisDay" => MixKind::OnThisDay,
            _ => {
                if let Some(seed) = text.strip_prefix("songRadio:") {
                    MixKind::SongRadio {
                        seed: TrackId(seed.parse::<i64>().map_err(|_| ActionError::InvalidArgument("mix"))?),
                    }
                } else if let Some(seed) = text.strip_prefix("vibeRadio:") {
                    MixKind::VibeRadio {
                        seed: TrackId(seed.parse::<i64>().map_err(|_| ActionError::InvalidArgument("mix"))?),
                    }
                } else {
                    return Err(ActionError::InvalidArgument("mix"));
                }
            }
        },
        Value::Object(_) => {
            serde_json::from_value::<MixKind>(raw.clone()).map_err(|_| ActionError::InvalidArgument("mix"))?
        }
        _ => return Err(ActionError::InvalidArgument("mix")),
    };
    Ok(PlayTarget::Mix(kind))
}

fn list_target(raw: &Value) -> Result<PlayTarget, ActionError> {
    if raw.is_string() {
        return Err(ActionError::UnresolvedList);
    }
    if !raw.is_object() {
        return Err(ActionError::InvalidArgument("list"));
    }
    if let Ok(spec) = serde_json::from_value::<DataSpec>(raw.clone())
        && let Some(target) = spec.play_target()
    {
        return Ok(target);
    }
    if let Ok(target) = serde_json::from_value::<PlayTarget>(raw.clone()) {
        return Ok(target);
    }
    Err(ActionError::InvalidArgument("list"))
}

fn parse_start(args: &Map<String, Value>, what: &PlayTarget) -> Result<Start, ActionError> {
    if let Some(seconds) = optional_number(args, "at")? {
        let ms = seconds * 1000.0;
        if !matches!(what, PlayTarget::Tracks(ids) if ids.len() == 1)
            || value(args, "start").is_some()
            || !(0.0..=f64::from(u32::MAX)).contains(&ms)
        {
            return Err(ActionError::InvalidArgument("at"));
        }
        return Ok(Start::Bookmark { ms: ms.round() as u32 });
    }
    match value(args, "start") {
        None => Ok(Start::First),
        Some(raw) => Ok(Start::Place {
            index: as_u32(raw, "start")?,
        }),
    }
}

fn parse_shuffle(args: &Map<String, Value>) -> Result<Option<ShuffleMode>, ActionError> {
    match value(args, "shuffle") {
        None => Ok(None),
        Some(Value::Bool(true)) => Ok(Some(ShuffleMode::Tracks)),
        Some(Value::Bool(false)) => Ok(Some(ShuffleMode::Off)),
        Some(Value::String(text)) => match text.as_str() {
            "off" => Ok(Some(ShuffleMode::Off)),
            "tracks" => Ok(Some(ShuffleMode::Tracks)),
            "albums" => Ok(Some(ShuffleMode::Albums)),
            "smart" => Ok(Some(ShuffleMode::Smart)),
            _ => Err(ActionError::InvalidArgument("shuffle")),
        },
        Some(_) => Err(ActionError::InvalidArgument("shuffle")),
    }
}

fn preset_arg(raw: &Value, app: &dyn AppData) -> Result<PresetId, ActionError> {
    if let Some(text) = raw.as_str() {
        if text == "next" {
            let presets = app.slices().home.borrow().presets.clone();
            if presets.is_empty() {
                return Err(ActionError::NoPreset);
            }
            let next = presets
                .iter()
                .position(|preset| preset.active)
                .map_or(0, |index| (index + 1) % presets.len());
            return presets.get(next).map(|preset| preset.id).ok_or(ActionError::NoPreset);
        }
        if let Ok(id) = text.trim().parse::<i64>() {
            return Ok(PresetId(id));
        }
        let presets = app.slices().home.borrow().presets.clone();
        return presets
            .iter()
            .find(|preset| preset.name == text)
            .map(|preset| preset.id)
            .ok_or(ActionError::InvalidArgument("to"));
    }
    json_id(raw).map(PresetId).ok_or(ActionError::InvalidArgument("to"))
}

fn theme_arg(raw: &Value, app: &dyn AppData) -> Result<ThemeMode, ActionError> {
    let text = raw.as_str().ok_or(ActionError::InvalidArgument("to"))?;
    match text {
        "next" => {
            let current = app.slices().theme.borrow().mode;
            Ok(match current {
                ThemeMode::System => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
                ThemeMode::Dark => ThemeMode::Amoled,
                ThemeMode::Amoled => ThemeMode::System,
                _ => ThemeMode::System,
            })
        }
        "system" => Ok(ThemeMode::System),
        "light" => Ok(ThemeMode::Light),
        "dark" => Ok(ThemeMode::Dark),
        "amoled" => Ok(ThemeMode::Amoled),
        _ => Err(ActionError::InvalidArgument("to")),
    }
}
