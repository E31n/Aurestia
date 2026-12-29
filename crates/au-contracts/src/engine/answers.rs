//! What the answers are made of.

use serde::{Deserialize, Serialize};

use super::{ItemOrigin, MixKind, QueueItem};
use crate::error::CoreError;
use crate::ids::{AlbumId, ArtistId, BookmarkId, CoverId, TrackId, UnixMs, VersionId};
use crate::model::{Album, Artist, Playlist, Track};
use crate::provider::RemoteTrack;

/// A song with what the queue has to know about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueEntry {
    pub track: TrackId,
    pub album: Option<AlbumId>,
    pub artist: Option<ArtistId>,
    pub duration_ms: u32,
    pub origin: ItemOrigin,
    pub rating: Option<u8>,
    pub last_played_at: Option<UnixMs>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixCard {
    pub kind: MixKind,
    /// The name of a song or artist: "Because you like …"
    pub because: Option<String>,
    pub covers: Vec<CoverId>,
    pub count: u32,
}

/// A headphone with a measured curve.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadphoneHit {
    pub key: String,
    pub name: String,
    pub measured_by: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackPage {
    pub items: Vec<Track>,
    /// Of the whole list.
    pub total: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumPage {
    pub items: Vec<Album>,
    pub total: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistPage {
    pub items: Vec<Artist>,
    pub total: u32,
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuePage {
    /// In play order.
    pub items: Vec<QueueItem>,
    pub total: u32,
    pub offset: u32,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetail {
    pub album: Album,
    /// `album`, `disc_no` and `track_no` of the songs are those of this album.
    pub discs: Vec<Vec<Track>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetail {
    pub artist: Artist,
    pub albums: Vec<Album>,
    pub appears_on: Vec<Album>,
    pub top: Vec<Track>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderPage {
    pub path: String,
    pub parent: Option<String>,
    pub folders: Vec<FolderEntry>,
    pub tracks: TrackPage,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    pub tracks: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHits {
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub lyrics: Vec<LyricHit>,
}

/// A line of lyrics that contains the text.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricHit {
    pub track: Track,
    pub line: String,
    pub start_ms: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveHit {
    /// Search-only presentation metadata. Keep the original media ID and tags unchanged.
    #[serde(default)]
    pub video: bool,
    pub track: RemoteTrack,
    /// The same song in the library, with likes and everything.
    pub known: Option<Track>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentItem {
    pub at: UnixMs,
    pub album: Option<Album>,
    pub track: Option<Track>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: BookmarkId,
    pub track: TrackId,
    pub start_ms: u32,
    /// `None`: a place, not a part.
    pub end_ms: Option<u32>,
    pub label: String,
    pub note: String,
    pub created_at: UnixMs,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsReport {
    pub plays: u32,
    pub listened_ms: u64,
    pub streak_days: u32,
    /// Songs heard for the first time.
    pub discovered: u32,
    pub top_tracks: Vec<Ranked>,
    pub top_artists: Vec<Ranked>,
    pub top_albums: Vec<Ranked>,
    pub by_day: Vec<DayTotal>,
    /// 24 numbers in milliseconds.
    pub by_hour: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ranked {
    /// Of a song, artist or album, depending on the list.
    pub id: i64,
    pub name: String,
    pub plays: u32,
    pub listened_ms: u64,
    pub cover: Option<CoverId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayTotal {
    /// `yyyymmdd`, local.
    pub day: i32,
    pub listened_ms: u64,
}

/// A file where there are files, else the picture itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
#[non_exhaustive]
pub enum CoverData {
    Path(String),
    Bytes(#[serde(with = "serde_bytes")] Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub track: TrackId,
    pub version: VersionId,
    pub title: String,
    pub state: DownloadState,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
    pub error: Option<CoreError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum DownloadState {
    Queued,
    Running,
    Done,
    Failed,
    Paused,
}
