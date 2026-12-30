//! What the screens ask for.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{
    AlbumDetail, AlbumPage, ArtistDetail, ArtistPage, Bookmark, CoverData, FolderPage, HeadphoneHit, LiveHit, MixCard,
    QueuePage, RecentItem, SearchHits, StatsReport, TrackPage,
};
use crate::home::{ArtPreview, ArtProblem, LobbyPreview};
use crate::ids::{AlbumId, ArtistId, CoverId, PlaylistId, PresetId, QueueId, SourceId, TrackId, WidgetId};
use crate::model::Playlist;
use crate::platform::{Private, Secret};
use crate::provider::{Health, SourceConfig};
use crate::widget::WidgetCatalog;

/// An untrusted script listing. Only a release attachment name is accepted as a download target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogPlugin {
    pub id: String,
    pub title: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub hosts: Vec<String>,
    pub asset: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginCatalog {
    pub repository: String,
    pub version: String,
    pub digest: String,
    pub plugins: Vec<CatalogPlugin>,
}

/// Paged reads. `limit` is at most 500, `offset` counts from 0.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum Query {
    /// Explicit file operations. The payload can contain private folder and server names.
    ExportPreferences,
    PreviewRestore {
        data: Private,
    },
    /// Dropping the previous query cancels a probe when the address changes.
    TestSource {
        config: SourceConfig,
        secret: Option<Secret>,
    },
    SourceLibraries {
        source: SourceId,
    },
    Tracks {
        filter: TrackFilter,
        sort: TrackSort,
        offset: u32,
        limit: u32,
    },
    Albums {
        filter: AlbumFilter,
        sort: AlbumSort,
        offset: u32,
        limit: u32,
    },
    Artists {
        offset: u32,
        limit: u32,
    },
    Album {
        id: AlbumId,
    },
    Artist {
        id: ArtistId,
    },
    /// Optional server text, loaded independently of the local artist page.
    ArtistBio {
        id: ArtistId,
    },
    Playlists,
    /// Effective sources of visible recordings across manual playlists.
    PlaylistSources,
    PlaylistArtwork {
        ids: Vec<PlaylistId>,
    },
    PlaylistItems {
        id: PlaylistId,
        offset: u32,
        limit: u32,
    },
    Folder {
        source: SourceId,
        path: String,
        offset: u32,
        limit: u32,
    },
    /// In the library.
    Search {
        text: String,
        limit: u32,
    },
    /// At a source that is not indexed.
    SearchSource {
        source: SourceId,
        text: String,
        limit: u32,
    },
    Queue {
        /// `None`: the active one.
        queue: Option<QueueId>,
        offset: u32,
        limit: u32,
    },
    Recent {
        what: RecentKind,
        limit: u32,
    },
    Bookmarks {
        track: Option<TrackId>,
    },
    Stats {
        range: StatsRange,
    },
    Cover {
        id: CoverId,
        px: u32,
    },
    /// For live search results. Answers `Cover`.
    RemoteCover {
        source: SourceId,
        key: String,
        px: u32,
    },
    TracksByIds {
        ids: Vec<TrackId>,
    },
    /// Read saved like state for live-source item IDs without contacting the provider.
    SourceLikes {
        source: SourceId,
        items: Vec<String>,
    },
    /// Read a GitHub release catalog without running plugin code.
    PluginCatalog {
        repository: String,
    },
    Mixes,
    Headphones {
        text: String,
        limit: u32,
    },
    ArtPreview {
        link: String,
    },
    Lobby {
        preset: PresetId,
    },
    /// Answers `Bytes`.
    ExportPack {
        preset: PresetId,
    },
    WidgetCatalog,
    WidgetManifest {
        id: WidgetId,
    },
    /// 400 values from 0 to 255 for equal parts of the song. Empty when unavailable. For a song that plays from a
    /// server the answer comes when all of it has arrived.
    Waveform {
        track: TrackId,
    },
    /// A moving picture for a song.
    Canvas {
        track: TrackId,
    },
    /// Reads a `path` from any slice in the browser, where paths are only keys. Answers `Bytes`.
    Blob {
        path: String,
    },
}

/// Review of a validated import against this device's current sources.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestorePreview {
    pub settings: u32,
    pub sources: Vec<String>,
    pub skipped: u32,
}

/// Visible songs in playlist order. Missing pictures keep their position in the grid.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistArtwork {
    pub id: PlaylistId,
    pub custom: Option<CoverId>,
    pub first_only: bool,
    pub tracks: Vec<Option<CoverId>>,
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum QueryResult {
    PreferencesBackup(Private),
    RestorePreview(RestorePreview),
    SourceHealth(Health),
    SourceLibraries(Vec<(String, String)>),
    /// Also for `PlaylistItems` and `TracksByIds`.
    Tracks(TrackPage),
    Albums(AlbumPage),
    Artists(ArtistPage),
    Album(AlbumDetail),
    Artist(ArtistDetail),
    ArtistBio(Option<String>),
    Playlists(Vec<Playlist>),
    PlaylistSources(Vec<(PlaylistId, Vec<SourceId>)>),
    PlaylistArtwork(Vec<PlaylistArtwork>),
    Folder(FolderPage),
    Search(SearchHits),
    /// For `SearchSource`.
    Live(Vec<LiveHit>),
    /// Items that have never been stored on this device are absent.
    SourceLikes(BTreeMap<String, bool>),
    Queue(QueuePage),
    Recent(Vec<RecentItem>),
    Bookmarks(Vec<Bookmark>),
    Stats(StatsReport),
    Cover(CoverData),
    PluginCatalog(PluginCatalog),
    Mixes(Vec<MixCard>),
    Headphones(Vec<HeadphoneHit>),
    ArtPreview(Result<ArtPreview, ArtProblem>),
    Lobby(Box<LobbyPreview>),
    WidgetCatalog(WidgetCatalog),
    WidgetManifest(Value),
    Waveform(#[serde(with = "serde_bytes")] Vec<u8>),
    Canvas(Option<String>),
    Bytes(#[serde(with = "serde_bytes")] Vec<u8>),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum TrackFilter {
    #[default]
    All,
    Liked,
    Album(AlbumId),
    Artist(ArtistId),
    Genre(String),
    Source(SourceId),
    Rules(SmartRules),
    /// Restrict a paged artist catalogue before sorting and counting.
    ArtistSearch {
        artist: ArtistId,
        text: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum AlbumFilter {
    #[default]
    All,
    Artist(ArtistId),
    Genre(String),
    Compilations,
    Source(SourceId),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackSort {
    pub by: TrackSortKey,
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum TrackSortKey {
    #[default]
    Title,
    Artist,
    Album,
    Added,
    LastPlayed,
    PlayCount,
    Duration,
    Rating,
    /// Stable for one day, and specific to the playlist when saved.
    Random,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumSort {
    pub by: AlbumSortKey,
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum AlbumSortKey {
    #[default]
    Title,
    Artist,
    Year,
    Added,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum RecentKind {
    Added,
    Played,
    OnThisDay,
    Liked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum StatsRange {
    Week,
    Month,
    Year,
    All,
}

/// What belongs into a smart playlist. At most 32 rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartRules {
    /// Else one of them is enough.
    pub match_all: bool,
    pub rules: Vec<Rule>,
    pub sort: TrackSort,
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub field: RuleField,
    pub op: RuleOp,
    pub value: RuleValue,
    pub negate: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum RuleField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Year,
    DurationMs,
    Rating,
    Liked,
    PlayCount,
    SkipCount,
    LastPlayed,
    Added,
    Bpm,
    Key,
    Codec,
    Lossless,
    Source,
    InPlaylist,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum RuleOp {
    Is,
    Contains,
    StartsWith,
    GreaterThan,
    LessThan,
    Between,
    WithinDays,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "value",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[non_exhaustive]
pub enum RuleValue {
    Text(String),
    Number(f64),
    Range { from: f64, to: f64 },
    Flag(bool),
    Days(u32),
    Id(i64),
}
