//! Every setting of the app: name, type, default and allowed values in one table.

use std::fmt;
use std::str::FromStr;

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::audio::{DspSettings, EqCurve};
use crate::engine::SettingsSlice;
use crate::home::Accent;
use crate::lyrics::LyricLayers;
use crate::theme::ThemeMode;

const DESKTOP: bool = !cfg!(any(target_os = "android", target_family = "wasm"));
const MIB: u64 = 1 << 20;

/// One row: `reader: Type = default, Variant "dotted.name", check`.
macro_rules! settings {
    ($($(#[$meta:meta])* $reader:ident: $ty:ty = $default:expr, $key:ident $name:literal, $check:expr;)+) => {
        /// A setting. In JSON its dotted name, like `"playback.autoplay"`.
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        #[non_exhaustive]
        pub enum SettingKey {
            $($(#[$meta])* $key,)+
            /// `ui.<name>`: the screens keep their own memory here, any JSON up to 16 KiB.
            Ui(String),
        }

        impl SettingKey {
            /// Every key except the open `Ui`.
            pub const ALL: &[SettingKey] = &[$(Self::$key),+];

            /// What counts while nothing was chosen.
            pub fn default_value(&self) -> Value {
                match self {
                    $(Self::$key => {
                        let value: $ty = $default;
                        serde_json::to_value(value).unwrap_or_default()
                    })+
                    Self::Ui(_) => Value::Null,
                }
            }

            /// Says what is wrong with a value, if anything.
            pub fn check(&self, value: &Value) -> Result<(), String> {
                match self {
                    $(Self::$key => check::<$ty>(value, $check),)+
                    Self::Ui(name) if name.is_empty() => Err("a UI setting needs a name".into()),
                    Self::Ui(_) => check_ui(value),
                }
            }
        }

        impl fmt::Display for SettingKey {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $(Self::$key => f.write_str($name),)+
                    Self::Ui(name) => write!(f, "ui.{name}"),
                }
            }
        }

        impl FromStr for SettingKey {
            type Err = String;

            fn from_str(name: &str) -> Result<Self, String> {
                match name {
                    $($name => Ok(Self::$key),)+
                    _ => match name.strip_prefix("ui.") {
                        Some(name) if !name.is_empty() => Ok(Self::Ui(name.into())),
                        _ => Err(format!("there is no setting {name:?}")),
                    },
                }
            }
        }

        /// The values, always valid: what is missing or wrong reads as the default.
        impl SettingsSlice {
            $($(#[$meta])* pub fn $reader(&self) -> $ty {
                self.read(&SettingKey::$key).unwrap_or_else(|| $default)
            })+
        }
    };
}

settings! {
    quality_wifi: Quality = Quality::Original, PlaybackQualityWifi "playback.quality.wifi", any;
    quality_metered: Quality = Quality::Kbps192, PlaybackQualityMetered "playback.quality.metered", any;
    /// Saved as a whole.
    dsp: DspSettings = DspSettings::default(), PlaybackDsp "playback.dsp", sound;
    /// Similar songs when the queue ends.
    autoplay: bool = true, PlaybackAutoplay "playback.autoplay", any;
    /// Blends songs like a DJ.
    automix: bool = false, PlaybackAutomix "playback.automix", any;
    playback_seek_step_s: u8 = 5, PlaybackSeekStep "playback.seek_step", |seconds| match *seconds {
        5 | 10 | 30 => Ok(()),
        _ => Err("playback.seek_step: 5, 10, 30".into()),
    };
    shuffle_rules: ShuffleRules = ShuffleRules::default(), ShuffleRules "shuffle.rules", |r| within(r.recency_weight, 0.0, 1.0);
    cache_limit_bytes: u64 = if DESKTOP { 2048 * MIB } else if cfg!(target_os = "android") { 1024 * MIB } else { 500 * MIB },
        CacheLimitBytes "cache.limit_bytes", any;
    downloads_quality: Quality = Quality::Original, DownloadsQuality "downloads.quality", any;
    /// Empty: the app's own folder.
    downloads_folder: String = String::new(), DownloadsFolder "downloads.folder", any;
    downloads_metered: bool = false, DownloadsMetered "downloads.metered", any;
    /// Looks for tempo, key and mood of the songs.
    library_analysis: bool = DESKTOP, LibraryAnalysis "library.analysis", any;
    /// Favourites and songs in own playlists stay visible while their source is off.
    library_keep_when_off: bool = true, LibraryKeepWhenOff "library.keep_when_off", any;
    /// Check GitHub for updates to verified official scripts on this device.
    plugins_auto_update: bool = false, PluginsAutoUpdate "plugins.auto_update", any;
    lyrics_online: bool = true, LyricsOnline "lyrics.online", any;
    /// Finds missing album covers online.
    covers_online: bool = true, CoversOnline "covers.online", any;
    lyrics_translate_always: bool = false, LyricsTranslateAlways "lyrics.translate_always", any;
    lyrics_layers: LyricLayers = LyricLayers::default(), LyricsLayers "lyrics.layers", any;
    lyrics_translate_to: String = "en".into(), LyricsTranslateTo "lyrics.translate_to", |tag| if tag.is_empty() { Err("must name a language".into()) } else { language(tag) };
    lyrics_translate_service: TranslateService = TranslateService::MyMemory, LyricsTranslateService "lyrics.translate_service", translate_service;
    theme_mode: ThemeMode = ThemeMode::System, ThemeMode "theme.mode", any;
    theme_accent: Accent = Accent::Auto, ThemeAccent "theme.accent", any;
    /// In percent.
    theme_contrast: u8 = 0, ThemeContrast "theme.contrast", |percent| within(f32::from(*percent), 0.0, 100.0);
    /// `None`: as the system says.
    theme_reduce_motion: Option<bool> = None, ThemeReduceMotion "theme.reduce_motion", any;
    scrobble_listenbrainz: bool = false, ScrobbleListenbrainz "scrobble.listenbrainz", any;
    scrobble_lastfm: bool = false, ScrobbleLastfm "scrobble.lastfm", any;
    server_status: bool = false, ServerStatus "scrobble.server_status", any;
    /// Zerochan wants the name of an account in every request.
    art_zerochan_user: String = String::new(), ArtZerochanUser "art.zerochan_user", |name| short(name, 64);
    /// The lobby is the first page.
    home_show_on_start: bool = true, HomeShowOnStart "home.show_on_start", any;
    /// Empty: no relay.
    connect_relay: String = String::new(), ConnectRelay "connect.relay", |url| if url.is_empty() { Ok(()) } else { web_address(url, &["https://", "wss://", "http://", "ws://"]) };
    /// Empty: the name the system has for this device.
    connect_device_name: String = String::new(), ConnectDeviceName "connect.device_name", |name| short(name, 64);
    /// Shows the playing song in Discord.
    discord_presence: bool = false, DiscordPresence "discord.presence", any;
    desktop_close_action: CloseAction = CloseAction::Ask, DesktopCloseAction "desktop.close_action", any;
    /// Empty: the language of the system.
    app_language: String = String::new(), AppLanguage "app.language", |tag| language(tag);
    /// Blocks every host except the user's own sources.
    privacy_offline_only: bool = false, PrivacyOfflineOnly "privacy.offline_only", any;
}

impl SettingsSlice {
    /// Prefer remote lyrics even if the song already has embedded or sidecar lyrics.
    pub const PREFER_ONLINE_LYRICS: &'static str = "lyrics.prefer_online";

    pub fn prefer_online_lyrics(&self) -> bool {
        self.ui::<bool>(Self::PREFER_ONLINE_LYRICS).unwrap_or(false)
    }

    /// Opt in to matching playback through the user's YouTube Music plugin.
    pub const DATA_SAVER: &'static str = "playback.data_saver";

    pub fn data_saver(&self) -> bool {
        DESKTOP && self.ui::<bool>(Self::DATA_SAVER).unwrap_or(false)
    }

    /// Retain streamed audio in the desktop player process instead of the playback folder.
    pub const SONG_MEMORY: &'static str = "songs.keep_in_memory";

    pub fn songs_in_memory(&self) -> bool {
        DESKTOP && self.ui::<bool>(Self::SONG_MEMORY).unwrap_or(false)
    }

    /// Allow a single Windows working-set trim after a sustained tray stay.
    pub const LIGHTWEIGHT_TRAY: &'static str = "tray.lightweight";

    pub fn lightweight_tray(&self) -> bool {
        self.ui::<bool>(Self::LIGHTWEIGHT_TRAY).unwrap_or(true)
    }

    /// One of the open `ui.` settings. `None` when nothing was kept, or something else than a `T`.
    pub fn ui<T: DeserializeOwned>(&self, name: &str) -> Option<T> {
        self.read(&SettingKey::Ui(name.into()))
    }

    fn read<T: DeserializeOwned>(&self, key: &SettingKey) -> Option<T> {
        let value = self.values.get(key).filter(|value| key.check(value).is_ok())?;
        T::deserialize(value).ok()
    }
}

impl Serialize for SettingKey {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for SettingKey {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}

// ---- types that only settings have --------------------------------------------------------------------------

/// The best a server may send. Lossy means Opus, or MP3 when the server cannot make Opus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Quality {
    #[default]
    Original,
    Kbps320,
    Kbps256,
    Kbps192,
    Kbps128,
    Kbps96,
}

/// How smart shuffle mixes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ShuffleRules {
    /// Songs between two of the same artist.
    pub artist_gap: u8,
    pub album_gap: u8,
    /// 0 to 1: how much a song that was just played moves back.
    pub recency_weight: f32,
    pub skip_under_s: u16,
    /// 0: none are left out.
    pub skip_rating_at_most: u8,
}

impl Default for ShuffleRules {
    fn default() -> Self {
        Self {
            artist_gap: 3,
            album_gap: 1,
            recency_weight: 0.5,
            skip_under_s: 0,
            skip_rating_at_most: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum TranslateService {
    #[default]
    MyMemory,
    /// The user's own server.
    LibreTranslate { url: String },
}

/// What closing the window does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum CloseAction {
    #[default]
    Ask,
    /// The music goes on.
    Tray,
    Quit,
}

// ---- checks -------------------------------------------------------------------------------------------------

type Checked = Result<(), String>;

fn check<T: DeserializeOwned>(value: &Value, rule: impl Fn(&T) -> Checked) -> Checked {
    let typed = T::deserialize(value).map_err(|error| error.to_string())?;
    rule(&typed)
}

fn any<T>(_: &T) -> Checked {
    Ok(())
}

fn within(number: f32, from: f32, to: f32) -> Checked {
    if (from..=to).contains(&number) {
        Ok(())
    } else {
        Err(format!("{number} is not between {from} and {to}"))
    }
}

fn short(text: &str, longest: usize) -> Checked {
    if text.chars().count() <= longest {
        Ok(())
    } else {
        Err(format!("longer than {longest} characters"))
    }
}

fn web_address(url: &str, schemes: &[&str]) -> Checked {
    let authority = schemes
        .iter()
        .find_map(|scheme| url.strip_prefix(scheme))
        .and_then(|rest| rest.split(['/', '?', '#']).next());
    if !url.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\')
        && authority.is_some_and(valid_authority)
    {
        Ok(())
    } else {
        Err(format!("use {} with a host and no credentials", schemes.join(" or ")))
    }
}

// The network layer parses the full URL. Reject missing hosts, user information and invalid ports
// before a value can enter a settings snapshot.
fn valid_authority(authority: &str) -> bool {
    let port = |n: &str| n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u16>().is_ok_and(|p| p != 0);
    if let Some(rest) = authority.strip_prefix('[') {
        let Some((host, tail)) = rest.split_once(']') else {
            return false;
        };
        return host.parse::<std::net::Ipv6Addr>().is_ok()
            && (tail.is_empty() || tail.strip_prefix(':').is_some_and(port));
    }
    let host = match authority.split_once(':') {
        None => authority,
        Some((host, n)) if port(n) => host,
        Some(_) => return false,
    };
    let host = host.strip_suffix('.').unwrap_or(host);
    !host.is_empty()
        && host.split('.').all(|part| {
            !part.is_empty()
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        })
}

/// `en`, `pt-BR`, `zh-Hant`. Whether anybody speaks it is not checked. Empty is left to the caller.
fn language(tag: &str) -> Checked {
    let part = |part: &str| (1..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric());
    if tag.is_empty() || tag.split('-').all(part) {
        Ok(())
    } else {
        Err(format!("{tag:?} is no language tag"))
    }
}

fn translate_service(service: &TranslateService) -> Checked {
    match service {
        TranslateService::LibreTranslate { url } => web_address(url, &["https://", "http://"]),
        TranslateService::MyMemory => Ok(()),
    }
}

fn sound(dsp: &DspSettings) -> Checked {
    within(dsp.volume, 0.0, 1.0)?;
    within(dsp.preamp_db, -15.0, 15.0)?;
    within(dsp.untagged_db, -15.0, 15.0)?;
    within(dsp.crossfade_ms as f32, 0.0, 12_000.0)?;
    within(dsp.speed, 0.5, 2.0)?;
    within(dsp.pitch_semitones, -12.0, 12.0)?;
    within(dsp.balance, -1.0, 1.0)?;
    dsp.eq.as_ref().map_or(Ok(()), curve)
}

fn curve(eq: &EqCurve) -> Checked {
    within(eq.preamp_db, -15.0, 15.0)?;
    if eq.bands.len() != EqCurve::CENTRES_HZ.len() {
        return Err(format!(
            "an equaliser has {} bands, not {}",
            EqCurve::CENTRES_HZ.len(),
            eq.bands.len()
        ));
    }
    eq.bands.iter().try_for_each(|band| {
        within(band.gain_db, -15.0, 15.0)?;
        within(band.freq_hz, 10.0, 24_000.0)?;
        within(band.q, 0.1, 20.0)
    })
}

fn check_ui(value: &Value) -> Checked {
    let bytes = value.to_string().len();
    if bytes <= 16 << 10 {
        Ok(())
    } else {
        Err(format!("{bytes} bytes are more than 16 KiB"))
    }
}
