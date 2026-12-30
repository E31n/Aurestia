//! Everything else that somebody can want.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{PlayTarget, Quality, SettingKey, SmartRules};
use crate::audio::EqCurve;
use crate::home::{Accent, Action, EditOp, Skin, SoundRef};
use crate::ids::{BookmarkId, EqProfileId, PlaylistId, PresetId, SourceId, TrackId, VersionId, WidgetId};
use crate::lyrics::LyricLayers;
use crate::model::Trim;
use crate::platform::{Private, Secret};
use crate::provider::SourceConfig;
use crate::theme::ThemeMode;
use crate::widget::{Permission, WidgetSource};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum LibraryIntent {
    SetLiked {
        what: PlayTarget,
        on: bool,
    },
    SetRating {
        what: PlayTarget,
        rating: Option<u8>,
    },
    SetTrim {
        track: TrackId,
        trim: Trim,
    },
    AddBookmark {
        track: TrackId,
        start_ms: u32,
        end_ms: Option<u32>,
        label: String,
        note: String,
    },
    EditBookmark {
        id: BookmarkId,
        label: String,
        note: String,
    },
    RemoveBookmark {
        id: BookmarkId,
    },
    SplitVersion {
        version: VersionId,
    },
    MergeTracks {
        keep: TrackId,
        merge: TrackId,
    },
}

/// A device-local choice. A picked file is imported once, never sent to the source.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[non_exhaustive]
pub enum PlaylistCover {
    Automatic,
    First,
    File { path: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum PlaylistIntent {
    Create {
        name: String,
        what: Option<PlayTarget>,
        source: Option<SourceId>,
    },
    Rename {
        id: PlaylistId,
        name: String,
    },
    SetCover {
        id: PlaylistId,
        choice: PlaylistCover,
    },
    Delete {
        id: PlaylistId,
    },
    Add {
        id: PlaylistId,
        what: PlayTarget,
    },
    Remove {
        id: PlaylistId,
        spots: Vec<Spot>,
    },
    Move {
        id: PlaylistId,
        from: Spot,
        to: u32,
    },
    SaveSmart {
        id: Option<PlaylistId>,
        name: String,
        rules: SmartRules,
    },
    KeepMine {
        id: PlaylistId,
    },
    TakeTheirs {
        id: PlaylistId,
    },
}

/// A place in a playlist. A sync may have moved things: when the song is no longer there, the nearest same song is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Spot {
    pub index: u32,
    pub track: TrackId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SourceIntent {
    Add {
        config: SourceConfig,
        secret: Option<Secret>,
    },
    /// Without a secret the old one stays.
    Update {
        config: SourceConfig,
        secret: Option<Secret>,
    },
    Remove {
        id: SourceId,
    },
    SetEnabled {
        id: SourceId,
        on: bool,
    },
    SetPriority {
        id: SourceId,
        priority: i32,
    },
    Rescan {
        id: SourceId,
        full: bool,
    },
    CancelScan {
        id: SourceId,
    },
    Plugin {
        change: PluginChange,
    },
}

/// What can be done with the programs in the plugin folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum PluginChange {
    /// On starts it, now and whenever the app starts.
    Toggle { id: String, on: bool },
    /// `None` forgets the value. A running plugin starts again with the new one.
    Set {
        id: String,
        key: String,
        value: Option<Secret>,
    },
    /// Remove an Android import after it has been disabled. Keep the source and settings.
    RemoveFiles { id: String },
    /// Private release access belongs to the updater, never to a plugin.
    UpdateAccess { value: Option<Secret> },
    /// Install and enable one script from the exact catalog the listener reviewed.
    Install {
        repository: String,
        id: String,
        digest: String,
    },
    /// Looks into the folder again.
    Reload,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum LyricsIntent {
    Refetch,
    Search {
        artist: String,
        title: String,
    },
    /// By `LyricsChoice::key`.
    Select {
        key: String,
    },
    /// The user's own. Empty removes it.
    SetText {
        body: String,
    },
    /// Apply only to the song whose editor supplied the text, even after a queued dispatch.
    SetTrackText {
        track: TrackId,
        body: String,
    },
    SetOffset {
        ms: i32,
    },
    /// Set both controls for the displayed version. Zero for both restores the source timing.
    SetTiming {
        track: TrackId,
        key: String,
        offset_ms: i32,
        drift_percent: i32,
    },
    SetLayers {
        layers: LyricLayers,
    },
    Translate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum ThemeIntent {
    SetMode {
        mode: ThemeMode,
    },
    SetAccent {
        accent: Accent,
    },
    SetContrast {
        percent: u8,
    },
    /// `None`: as the system says.
    SetReduceMotion {
        on: Option<bool>,
    },
    /// The window tells it at the start and after every change. Nothing is saved.
    SystemLooks {
        dark: bool,
    },
}

#[allow(
    clippy::large_enum_variant,
    reason = "a saved skin is large, but nobody sends many; how large depends on the features of serde_json"
)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum HomeIntent {
    Apply {
        preset: PresetId,
    },
    SaveAs {
        name: String,
    },
    Rename {
        preset: PresetId,
        name: String,
    },
    Delete {
        preset: PresetId,
    },
    Edit {
        op: EditOp,
    },
    Undo,
    Redo,
    /// Somebody touched a tile or a picture.
    Act {
        action: Action,
    },
    /// Plays a short sound of the skin or of a reaction.
    Sound {
        sound: SoundRef,
    },
    SaveSkin {
        skin: Skin,
    },
    DeleteSkin {
        id: String,
    },
    ImportPack {
        file: FileInput,
    },
    ConfirmImport {
        /// `PackReview::id`: what is confirmed is what was shown.
        review: String,
        grants: Vec<Permission>,
        allow_hosts: Vec<String>,
    },
    /// Loads pictures again that could not be loaded.
    RetryArt,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum WidgetIntent {
    Inspect {
        source: WidgetSource,
    },
    Install {
        /// `WidgetReview::id`: what is installed is what was shown.
        review: String,
        grants: Vec<Permission>,
    },
    Remove {
        id: WidgetId,
    },
    SetGrants {
        id: WidgetId,
        grants: Vec<Permission>,
    },
    /// `instance` is the id of the tile. For one that is already there it changes size and settings.
    Mount {
        instance: String,
        id: WidgetId,
        width: f32,
        height: f32,
        config: Value,
    },
    Unmount {
        instance: String,
    },
    /// `node` is `Common::press` or `Common::hold` of a block.
    Press {
        instance: String,
        node: String,
    },
    SaveOwn {
        id: Option<WidgetId>,
        manifest: Value,
    },
    Preview {
        instance: String,
        manifest: Value,
        width: f32,
        height: f32,
        config: Value,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum DownloadIntent {
    Add {
        what: PlayTarget,
        quality: Quality,
    },
    /// Also deletes a finished one.
    Cancel {
        version: VersionId,
    },
    Remove {
        what: PlayTarget,
    },
    SetCacheLimit {
        bytes: u64,
    },
    /// Remove disposable playback copies without changing the configured limit.
    ClearPlaybackCache,
    PauseAll,
    ResumeAll,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SettingsIntent {
    RestorePreferences {
        data: Private,
    },
    Set {
        key: SettingKey,
        value: Value,
    },
    Reset {
        key: SettingKey,
    },
    /// Last.fm without a secret starts its login in the browser.
    Login {
        service: LoginService,
        secret: Option<Secret>,
    },
    Logout {
        service: LoginService,
    },
}

// Even rejected inputs can include credentials, and UI settings contain arbitrary data.
impl std::fmt::Debug for SettingsIntent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RestorePreferences { .. } => f.write_str("RestorePreferences(..)"),
            Self::Set { key, .. } => f.debug_struct("Set").field("key", key).finish_non_exhaustive(),
            Self::Reset { key } => f.debug_struct("Reset").field("key", key).finish(),
            Self::Login { service, .. } => f
                .debug_struct("Login")
                .field("service", service)
                .finish_non_exhaustive(),
            Self::Logout { service } => f.debug_struct("Logout").field("service", service).finish(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum LoginService {
    ListenBrainz,
    LastFm,
    Translate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum SoundIntent {
    SaveEq {
        id: Option<EqProfileId>,
        name: String,
        curve: EqCurve,
    },
    DeleteEq {
        id: EqProfileId,
    },
    ImportEq {
        name: String,
        /// AutoEq or Equalizer APO.
        text: String,
    },
    /// By `HeadphoneHit::key`.
    UseHeadphones {
        key: String,
    },
    /// Keeps the current sound for that output.
    SaveDevice {
        device: String,
    },
    ForgetDevice {
        device: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum ConnectIntent {
    MakePairLink,
    /// The link holds the key of the group.
    Pair {
        link: Private,
    },
    Unpair {
        device: String,
    },
    /// `None`: this one again.
    Control {
        device: Option<String>,
    },
    MoveTo {
        device: String,
    },
    MoveHere {
        device: String,
    },
    CreateRoom {
        name: String,
    },
    JoinRoom {
        link: Private,
    },
    LeaveRoom,
    SetRoom {
        guests_can_add: bool,
        share_audio: bool,
    },
}

/// The browser has no paths, it hands over the file itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum FileInput {
    Path(String),
    Bytes(#[serde(with = "serde_bytes")] Vec<u8>),
}
