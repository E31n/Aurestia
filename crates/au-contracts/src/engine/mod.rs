//! What screens and the engine say to each other: intents, slices, queries.

mod answers;
mod intents;
mod playing;
mod queries;
mod settings;
mod slices;

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::audio::PcmTap;
use crate::error::CoreError;
use crate::nav::Route;
use crate::platform::Private;
use crate::rt::{BoxFut, MaybeSend, MaybeSync};
use crate::widget::{Permission, WidgetFrame};

pub use self::answers::*;
pub use self::intents::*;
pub use self::playing::*;
pub use self::queries::*;
pub use self::settings::{CloseAction, Quality, SettingKey, ShuffleRules, TranslateService};
pub use self::slices::*;

pub trait EngineApi: MaybeSend + MaybeSync {
    /// Never blocks and never fails. What goes wrong comes back as a [`Notice`].
    fn dispatch(&self, intent: Intent);
    /// A strictly increasing, nonzero ID shared by every seek producer attached to this engine.
    /// Reserve at release time. All windows, media keys and actions must use the same allocator.
    fn next_seek_sequence(&self) -> u64;
    fn slices(&self) -> &Slices;
    /// One tile, so only that one is drawn again. Never mounts anything: before the first frame it holds an empty one.
    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>>;
    /// Dropping the future cancels the query.
    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>>;
    /// Each one is handed out once. Dropping the future loses nothing.
    fn next_notice(&self) -> BoxFut<'static, Notice>;
    /// Things only a screen can do. Each one is handed out once.
    fn next_request(&self) -> BoxFut<'static, UiRequest>;
    /// What is being heard, for visualisers.
    fn tap(&self) -> Option<Arc<dyn PcmTap>>;
    /// The clock behind every field named `…_mono_ms`.
    fn mono_ms(&self) -> u64;
}

/// What is true right now. The newest value wins; cheap to clone.
#[derive(Clone, Debug)]
pub struct Slices {
    pub playback: watch::Receiver<Arc<PlaybackSlice>>,
    pub queue: watch::Receiver<Arc<QueueSlice>>,
    pub library: watch::Receiver<Arc<LibrarySlice>>,
    pub sources: watch::Receiver<Arc<SourcesSlice>>,
    pub lyrics: watch::Receiver<Arc<LyricsSlice>>,
    pub theme: watch::Receiver<Arc<ThemeSlice>>,
    pub home: watch::Receiver<Arc<HomeSlice>>,
    pub widgets: watch::Receiver<Arc<WidgetsSlice>>,
    pub downloads: watch::Receiver<Arc<DownloadsSlice>>,
    pub settings: watch::Receiver<Arc<SettingsSlice>>,
    pub connect: watch::Receiver<Arc<ConnectSlice>>,
    pub sound: watch::Receiver<Arc<SoundSlice>>,
    pub system: watch::Receiver<Arc<SystemSlice>>,
}

/// A short message to the user.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub level: NoticeLevel,
    /// Names the text, which the screen translates and fills with `args`.
    pub key: String,
    pub args: BTreeMap<String, String>,
    /// A button on it, like "Undo".
    pub action: Option<Intent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// From tiles, the tray, the command line and browser logins. The shell carries them out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum UiRequest {
    Open {
        route: Route,
    },
    /// Something from the command palette.
    Command {
        id: String,
        /// `None`: the user of this device chose it. Else a widget or an imported lobby asks, and this is all it may do.
        grants: Option<Vec<Permission>>,
    },
    Browse {
        url: Private,
        /// Show the address and wait for a yes.
        ask: bool,
    },
    /// Bring the window to the front.
    Raise,
}

/// What the user wants. A new value for something continuous (volume, seek, speed, …) replaces a waiting one; all others
/// are carried out one by one, in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
#[expect(clippy::large_enum_variant, reason = "a saved skin is large, but nobody sends many")]
pub enum Intent {
    Playback(PlaybackIntent),
    Queue(QueueIntent),
    Library(LibraryIntent),
    Playlist(PlaylistIntent),
    Source(SourceIntent),
    Lyrics(LyricsIntent),
    Theme(ThemeIntent),
    Home(HomeIntent),
    Widget(WidgetIntent),
    Download(DownloadIntent),
    Settings(SettingsIntent),
    Sound(SoundIntent),
    Connect(ConnectIntent),
}
