//! What the screens show without asking.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{DownloadItem, LoginService, Quality, RepeatMode, SettingKey, ShuffleMode, SleepMode};
use crate::audio::{AmbientLayer, DspSettings, EqCurve, GainMode, OutputDevice, Span};
use crate::error::CoreError;
use crate::home::{Accent, ArtState, HomeDoc, PackReview, PresetSummary, Skin};
use crate::ids::{CoverId, EqProfileId, QueueId, TrackId, UnixMs, VersionId};
use crate::json::Problem;
use crate::lyrics::{LyricLayers, LyricsChoice, LyricsDoc, LyricsState};
use crate::model::{AudioFormat, Track, Trim};
use crate::platform::{Battery, Network, Private};
use crate::provider::{Capabilities, SourceConfig};
use crate::theme::{ThemeMode, ThemeTokens};
use crate::widget::{WidgetInfo, WidgetReview};

/// Changes at most four times a second. In between, [`position_at`](Self::position_at) says where the song is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSlice {
    pub status: PlayStatus,
    /// New for every start of a song, also when it repeats.
    pub play: u64,
    pub track: Option<Track>,
    pub version: Option<VersionId>,
    pub format: Option<AudioFormat>,
    pub position_ms: u32,
    pub at_mono_ms: u64,
    /// The highest `sequence` of a `SeekTo` that this already contains. 0: none.
    pub seek_sequence: u64,
    pub duration_ms: u32,
    pub buffered: Vec<Span>,
    /// Present only while a slow stream is being fetched to completion.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_percent: Option<u8>,
    pub dsp: DspSettings,
    pub loop_range: Option<Span>,
    pub sleep: Option<SleepState>,
    pub output: Option<OutputDevice>,
    pub outputs: Vec<OutputDevice>,
    pub ambient: Vec<AmbientLayer>,
    pub stop_after_current: bool,
    pub transcoded: bool,
    pub error: Option<CoreError>,
    /// Cut still enforced by the decoder if the saved markers changed after loading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loaded_trim: Option<Trim>,
}

impl PlaybackSlice {
    /// Where the song is at a moment of the clock [`mono_ms`](super::EngineApi::mono_ms).
    pub fn position_at(&self, mono_ms: u64) -> u32 {
        if self.status != PlayStatus::Playing {
            return self.position_ms;
        }
        let since = mono_ms.saturating_sub(self.at_mono_ms) as f64 * f64::from(self.dsp.speed);
        if let Some(Span { start_ms, end_ms }) = self.loop_range
            && start_ms < end_ms
            && end_ms <= self.duration_ms
            && self.position_ms <= end_ms
        {
            let position = f64::from(self.position_ms) + since;
            if position >= f64::from(end_ms) {
                let offset = (position - f64::from(end_ms)) % f64::from(end_ms - start_ms);
                return start_ms + offset as u32;
            }
        }
        let end = self.duration_ms.max(self.position_ms);
        ((f64::from(self.position_ms) + since) as u32).min(end)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum PlayStatus {
    #[default]
    Idle,
    Loading,
    Playing,
    Paused,
    Buffering,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepState {
    pub mode: SleepMode,
    pub ends_at_mono_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSlice {
    pub active: QueueId,
    pub queues: Vec<QueueSummary>,
    pub count: u32,
    pub current: Option<QueueItem>,
    /// Of `current`, from 0.
    pub place: Option<u32>,
    /// At most 50.
    pub next: Vec<QueueItem>,
    /// All entries after `current`, including those beyond `next`, at normal speed with known trims.
    /// Zero if no entries remain or any remaining duration is unknown.
    pub after_current_ms: u64,
    pub shuffle: ShuffleMode,
    pub repeat: RepeatMode,
    /// Goes up when entries come, go or move, not when the next song starts.
    pub revision: u64,
}

impl QueueSlice {
    /// Maximum number of upcoming entries in `next`.
    pub const NEXT_LIMIT: usize = 50;
}

impl Default for QueueSlice {
    fn default() -> Self {
        Self {
            active: QueueId(0), // names nothing, the database counts from 1
            queues: Vec::new(),
            count: 0,
            current: None,
            place: None,
            next: Vec::new(),
            after_current_ms: 0,
            shuffle: ShuffleMode::Off,
            repeat: RepeatMode::Off,
            revision: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub ordinal: u32,
    pub track: TrackId,
    pub title: String,
    pub artist: String,
    pub cover: Option<CoverId>,
    pub duration_ms: u32,
    pub origin: ItemOrigin,
}

/// Why a song is in the queue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ItemOrigin {
    /// It is part of what was started.
    #[default]
    Context,
    /// The user put it there.
    UserNext,
    /// Added when the queue ran out.
    Autoplay,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSummary {
    pub id: QueueId,
    pub name: String,
    pub icon: String,
    pub count: u32,
    pub current_title: Option<String>,
    pub position_ms: u32,
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySlice {
    pub tracks: u32,
    pub albums: u32,
    pub artists: u32,
    pub total_ms: u64,
    pub analysed: u32,
    /// Goes up when lists must be read again.
    pub revision: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcesSlice {
    pub sources: Vec<SourceStatus>,
    /// The plugins in the folder below, whether they are on or not.
    #[serde(default)]
    pub plugins: Vec<PluginStatus>,
    /// Where plugins are put. `None` where the app cannot start any.
    #[serde(default)]
    pub plugin_folder: Option<String>,
    /// Only the presence of a device-local update credential is published.
    #[serde(default)]
    pub plugin_update_access: bool,
    #[serde(default)]
    pub plugin_install: Option<PluginInstall>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginInstall {
    pub repository: String,
    pub id: String,
    pub busy: bool,
    pub error: Option<String>,
}

impl SourcesSlice {
    /// Only the running plugin and its own enabled provider may receive song searches.
    pub fn youtube_music(&self) -> Option<crate::ids::SourceId> {
        const ID: &str = "youtube-music";
        if !self
            .plugins
            .iter()
            .any(|p| p.id == ID && p.on && p.state == PluginState::Running)
        {
            return None;
        }
        self.sources
            .iter()
            .find(|source| {
                let config = &source.config;
                config.enabled
                    && config.kind == crate::provider::SourceKind::HttpPlugin
                    && config.options["plugin"] == ID
                    && matches!(source.state, SourceState::Idle | SourceState::Syncing { .. })
            })
            .map(|source| source.config.id)
    }
}

/// A folder in the plugin folder that brings songs: a script in a sandbox, or a program beside the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginStatus {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    /// One of the app's own pictures by name.
    pub icon: String,
    pub on: bool,
    pub state: PluginState,
    /// A page the plugin shows in the browser while it runs, to sign in for example.
    pub page: Option<String>,
    /// The only hosts a script can talk to. `None`: a program, which can do whatever the user can.
    pub reaches: Option<Vec<String>>,
    pub options: Vec<PluginOption>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum PluginState {
    #[default]
    Off,
    Starting,
    Running,
    /// `message` is the last thing it said, or what is wrong with its files.
    Failed {
        message: String,
    },
}

/// Something the plugin asks the user for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginOption {
    pub key: String,
    pub label: String,
    pub help: String,
    pub kind: PluginOptionKind,
    /// A switch is `true` or `false`. Always empty for a secret.
    pub value: String,
    /// Whether something is kept, which is all that is said about a secret.
    pub kept: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum PluginOptionKind {
    Text,
    Secret,
    Switch,
    Choice { options: Vec<String> },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub config: SourceConfig,
    pub state: SourceState,
    pub tracks: u32,
    pub last_sync_at: Option<UnixMs>,
    pub capabilities: Capabilities,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SourceState {
    Idle,
    Syncing { done: u32, total: Option<u32> },
    Offline,
    NeedsLogin,
    Failed { error: CoreError },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsSlice {
    pub track: Option<TrackId>,
    pub state: LyricsState,
    /// Line and word timestamps already include drift. Subtract offset_ms to seek.
    pub doc: Option<Arc<LyricsDoc>>,
    pub choices: Vec<LyricsChoice>,
    pub offset_ms: i32,
    pub layers: LyricLayers,
    /// A translation is in progress for the displayed lyrics.
    #[serde(default)]
    pub translating: bool,
    /// Opaque version identifier for SetTiming, available only for synced lyrics.
    #[serde(default)]
    pub timing_key: Option<String>,
    /// Percentage points relative to normal lyric speed, from -50 to +50.
    #[serde(default)]
    pub drift_percent: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSlice {
    pub mode: ThemeMode,
    pub accent: Accent,
    pub tokens: Arc<ThemeTokens>,
    /// In percent.
    pub contrast: u8,
    pub reduce_motion: bool,
    /// The cover to blur behind the app. It changes together with the tokens, `None` while there is none.
    pub backdrop: Option<CoverId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeSlice {
    pub doc: Arc<HomeDoc>,
    /// What this app could not read in it.
    pub problems: Vec<Problem>,
    /// Built in, newer, or with such parts: the first change makes a copy.
    pub copy_on_edit: bool,
    pub skin: Arc<Skin>,
    /// All to choose from.
    pub skins: Arc<Vec<Skin>>,
    pub scene: ArtState,
    pub hero: ArtState,
    /// Backgrounds of tiles by the id of the tile; clips of reactions as `hero/<index>` and `scene/<index>`.
    pub pictures: BTreeMap<String, ArtState>,
    pub presets: Vec<PresetSummary>,
    pub can_undo: bool,
    pub can_redo: bool,
    pub pending_import: Option<PackReview>,
}

impl Default for HomeSlice {
    /// An empty lobby whose pictures are still on their way.
    fn default() -> Self {
        let waiting = || ArtState::Loading {
            fallback: "dawn-relay".into(),
        };
        Self {
            doc: Arc::default(),
            problems: Vec::new(),
            copy_on_edit: false,
            skin: Arc::default(),
            skins: Arc::default(),
            scene: waiting(),
            hero: waiting(),
            pictures: BTreeMap::new(),
            presets: Vec::new(),
            can_undo: false,
            can_redo: false,
            pending_import: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WidgetsSlice {
    /// Built-in, installed and own ones.
    pub installed: Vec<WidgetInfo>,
    /// By instance.
    pub problems: BTreeMap<String, Vec<Problem>>,
    pub review: Option<WidgetReview>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsSlice {
    pub items: Vec<DownloadItem>,
    pub used_bytes: u64,
    pub cache_bytes: u64,
    pub cache_limit: u64,
    pub free_bytes: Option<u64>,
    pub paused: bool,
}

/// Read it through its methods, like `autoplay()` or `theme_mode()`. They always give a valid value.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSlice {
    pub values: Arc<BTreeMap<SettingKey, Value>>,
    pub logins: Vec<LoginStatus>,
}

impl std::fmt::Debug for SettingsSlice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsSlice")
            .field("settings", &self.values.len())
            .field("logins", &self.logins.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginStatus {
    pub service: LoginService,
    pub state: LoginState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum LoginState {
    Off,
    /// For the user, in the browser.
    Waiting {
        url: Private,
    },
    On {
        name: String,
    },
    Failed {
        error: CoreError,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundSlice {
    pub eq_profiles: Vec<EqProfile>,
    pub devices: Vec<DeviceProfile>,
    pub active_eq: Option<EqProfileId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqProfile {
    pub id: EqProfileId,
    pub name: String,
    pub origin: EqOrigin,
    pub curve: EqCurve,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum EqOrigin {
    Builtin,
    Headphones,
    Imported,
    User,
}

/// What is remembered for one output. `None` leaves it as it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfile {
    /// `OutputDevice::key`
    pub device: String,
    pub name: String,
    pub eq: Option<EqProfileId>,
    pub gain_mode: Option<GainMode>,
    pub quality: Option<Quality>,
    pub volume: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemSlice {
    pub network: Network,
    /// `None` when it only runs on mains.
    pub battery: Option<Battery>,
    pub version: String,
    pub warnings: Vec<SystemWarning>,
}

/// Something that lasts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SystemWarning {
    /// There is no keychain.
    SecretsInFile,
    /// The browser gave no lasting storage.
    StorageMayBeCleared,
    /// A module broke. Starting the app again helps.
    PartFailed {
        name: String,
    },
    DatabaseRestored {
        from: UnixMs,
    },
    DatabaseRebuilt,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectSlice {
    pub relay: LinkState,
    pub devices: Vec<PeerDevice>,
    pub controlling: Option<String>,
    pub pair_link: Option<Private>,
    pub room: Option<RoomState>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum LinkState {
    #[default]
    Off,
    Connecting,
    Online,
    Failed {
        error: CoreError,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerDevice {
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub online: bool,
    pub playing: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum DeviceKind {
    Desktop,
    Phone,
    Tablet,
    Browser,
}

/// Listening together.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomState {
    pub name: String,
    pub link: Private,
    pub people: Vec<Person>,
    pub guests_can_add: bool,
    pub share_audio: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub name: String,
    pub host: bool,
    pub me: bool,
}
