//! Where music comes from: folders, Subsonic, Jellyfin, external plugins. One trait for all.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{CoreError, ErrorCode};
use crate::ids::{SourceId, UnixMs};
use crate::lyrics::RawLyrics;
use crate::model::{AudioFormat, Codec, ReplayGain};
use crate::platform::Private;
use crate::rt::{BoxFut, MaybeSend, MaybeSync};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum SourceKind {
    Local,
    Subsonic,
    Jellyfin,
    HttpPlugin,
}

/// Never holds a password; that is in the platform's keychain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceConfig {
    pub id: SourceId,
    pub kind: SourceKind,
    pub name: String,
    pub enabled: bool,
    /// Higher wins when two versions are equally good.
    pub priority: i32,
    pub base_url: Option<String>,
    pub username: Option<String>,
    /// Depends on `kind`: `plan/contracts/02-provider.md`.
    pub options: serde_json::Value,
}

impl SourceConfig {
    /// Omitted means all current and future libraries. Never widen malformed options to all.
    pub fn library_ids(&self) -> Result<Option<Vec<String>>, CoreError> {
        let Some(value) = self.options.get("libraryIds") else {
            return Ok(None);
        };
        let invalid = || CoreError::new(ErrorCode::InvalidInput, "invalid music library selection");
        let ids = value.as_array().ok_or_else(invalid)?;
        if !matches!(self.kind, SourceKind::Jellyfin | SourceKind::Subsonic) || ids.is_empty() || ids.len() > 256 {
            return Err(invalid());
        }
        let mut selected = Vec::with_capacity(ids.len());
        for value in ids {
            let id = value.as_str().ok_or_else(invalid)?;
            if !valid_library_id(id) || selected.iter().any(|other| other == id) {
                return Err(invalid());
            }
            selected.push(id.to_owned());
        }
        Ok(Some(selected))
    }
}

pub fn valid_library_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && id.trim() == id && !id.contains(char::is_control)
}

/// Server biographies can include HTML links. Render just the bounded plain text.
pub fn biography_text(raw: &str) -> Option<String> {
    let mut text = String::new();
    let mut in_tag = false;
    for ch in raw.chars().take(32_768) {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                text.push(' ');
            }
            _ if in_tag => {}
            _ if ch.is_control() => text.push(' '),
            _ => text.push(ch),
        }
    }
    let decoded = text
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    let plain = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    (!plain.is_empty()).then(|| plain.chars().take(4096).collect())
}

bitflags::bitflags! {
    /// What a source can do. Crosses borders as its number.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Capabilities: u32 {
        const INDEXABLE = 1;
        const LIVE_SEARCH = 2;
        const LIKES = 4;
        const RATINGS = 8;
        const PLAYLISTS_READ = 16;
        const PLAYLISTS_WRITE = 32;
        const LYRICS = 64;
        const WORD_LYRICS = 128;
        const SIMILAR = 256;
        const REPORT = 512;
        const TRANSCODE = 1024;
        const QUEUE_SYNC = 2048;
        const CHANGE_FEED = 4096;
    }
}

impl Serialize for Capabilities {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_u32(self.bits())
    }
}

impl<'de> Deserialize<'de> for Capabilities {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        u32::deserialize(from).map(Self::from_bits_retain)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    pub latency_ms: u32,
    pub server_name: String,
    pub server_version: Option<String>,
    pub capabilities: Capabilities,
    pub warning: Option<String>,
}

fn unsupported<'a, T: 'a>() -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that")) })
}

/// Stable provider IDs and their display names, in server order.
pub type MusicLibraries = Vec<(String, String)>;

pub trait MediaProvider: MaybeSend + MaybeSync {
    fn source(&self) -> SourceId;
    fn kind(&self) -> SourceKind;
    fn capabilities(&self) -> Capabilities;
    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>>;
    /// Pushes batches of at most 500 and looks at `cancelled()` between them. Returns where to go on next time.
    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>>;
    /// Asked right before playing, and again after `expires_at`. Never downloads the whole file.
    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>>;

    fn search<'a>(&'a self, _query: &'a str, _limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        unsupported()
    }
    /// Interactive search may include additional media. The engine attaches library matches.
    fn search_live<'a>(
        &'a self,
        query: &'a str,
        limit: u32,
    ) -> BoxFut<'a, Result<Vec<crate::engine::LiveHit>, CoreError>> {
        Box::pin(async move {
            Ok(self
                .search(query, limit)
                .await?
                .into_iter()
                .map(|track| crate::engine::LiveHit {
                    track,
                    known: None,
                    video: false,
                })
                .collect())
        })
    }

    /// All accessible music libraries (stable provider ID and display name), including deselected ones.
    fn libraries(&self) -> BoxFut<'_, Result<MusicLibraries, CoreError>> {
        unsupported()
    }
    /// Optional plain text for an exact credit from this source.
    fn artist_bio<'a>(&'a self, _name: &'a str) -> BoxFut<'a, Result<Option<String>, CoreError>> {
        Box::pin(async { Ok(None) })
    }
    /// Artist names and provider cover keys, fetched independently of the track scan.
    fn artist_pictures(&self) -> BoxFut<'_, Result<BTreeMap<String, String>, CoreError>> {
        unsupported()
    }
    fn cover<'a>(&'a self, _key: &'a str, _px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        unsupported()
    }
    fn lyrics<'a>(&'a self, _item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        unsupported()
    }
    fn set_liked<'a>(&'a self, _item: &'a str, _liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
        unsupported()
    }
    fn set_rating<'a>(&'a self, _item: &'a str, _rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        unsupported()
    }
    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        unsupported()
    }
    fn write_playlist<'a>(&'a self, _change: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        unsupported()
    }
    fn report<'a>(&'a self, _event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
        unsupported()
    }
    fn similar<'a>(&'a self, _item: &'a str, _limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        unsupported()
    }
}

/// All sources that are there. The engine implements it; sync, lyrics, covers and downloads ask it.
pub trait Providers: MaybeSend + MaybeSync {
    fn get(&self, id: SourceId) -> Option<Arc<dyn MediaProvider>>;
    fn enabled(&self) -> Vec<Arc<dyn MediaProvider>>;
}

/// Takes in what a scan finds.
pub trait ScanSink: MaybeSend {
    /// Ready once the batch is stored, so a fast source waits for the database.
    fn batch(&mut self, batch: ScanBatch) -> BoxFut<'_, Result<(), CoreError>>;
    /// What the library already has of this source, by item.
    fn known(&mut self) -> BoxFut<'_, Result<BTreeMap<String, Stamp>, CoreError>>;
    /// Seen again, nothing new. One that was missing is back.
    fn unchanged(&mut self, items: Vec<String>) -> BoxFut<'_, Result<(), CoreError>>;
    fn cancelled(&self) -> bool;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Stamp {
    pub size_bytes: Option<u64>,
    pub modified_at: Option<UnixMs>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanBatch {
    pub upserts: Vec<RemoteTrack>,
    pub removed: Vec<String>,
    pub done: u32,
    pub total: Option<u32>,
}

/// Means something only to the provider that made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SyncCursor(pub String);

/// A song as its source describes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteTrack {
    /// Names one file or song for good. Local files: `<root id>/<path below the root>`.
    pub item: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub disc_no: Option<u16>,
    pub track_no: Option<u16>,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    pub duration_ms: u32,
    pub format: AudioFormat,
    pub size_bytes: Option<u64>,
    pub path: Option<String>,
    pub cover_key: Option<String>,
    pub mbid_recording: Option<String>,
    pub mbid_album: Option<String>,
    pub gain: ReplayGain,
    pub liked: Option<bool>,
    /// 0 is "not rated", `None` "the server does not say".
    pub rating: Option<u8>,
    pub play_count: Option<u32>,
    pub last_played_at: Option<UnixMs>,
    pub added_at: Option<UnixMs>,
    pub modified_at: Option<UnixMs>,
    pub compilation: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamRequest {
    /// `None` is the original.
    pub max_kbps: Option<u32>,
    pub accept: Vec<Codec>,
    pub start_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum StreamSource {
    File {
        path: String,
    },
    Http {
        /// Often with a token in it.
        url: Private,
        headers: Vec<Header>,
        supports_range: bool,
        content_length: Option<u64>,
        expires_at: Option<UnixMs>,
        format: AudioFormat,
    },
    /// Browser storage or an opaque handle to a desktop playback buffer.
    Blob {
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    pub name: String,
    pub value: Private,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackReport {
    pub item: String,
    pub state: ReportState,
    pub position_ms: u32,
    pub started_at: UnixMs,
    pub rate: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum ReportState {
    Started,
    Progress,
    Paused,
    Stopped,
    Scrobble,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePlaylist {
    pub key: String,
    pub name: String,
    pub items: Vec<String>,
    pub revision: Option<String>,
    pub writable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum PlaylistWrite {
    Create {
        name: String,
        items: Vec<String>,
    },
    Replace {
        key: String,
        items: Vec<String>,
        /// The revision this change was made on.
        base: Option<String>,
    },
    Rename {
        key: String,
        name: String,
        /// The revision seen by the editor, or None for a source without revisions.
        base: Option<String>,
    },
    Delete {
        key: String,
        base: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimilarItem {
    pub item: String,
    pub score: f32,
}
