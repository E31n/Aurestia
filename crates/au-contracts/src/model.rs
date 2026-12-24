//! Songs, albums, artists, playlists.

use serde::{Deserialize, Serialize};

use crate::engine::SmartRules;
use crate::ids::{AlbumId, ArtistId, CoverId, PlaylistId, SourceId, TrackId, UnixMs, VersionId};

/// One recording. What it shows comes from its best version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: TrackId,
    pub title: String,
    /// In display order, never empty.
    pub artists: Vec<ArtistRef>,
    /// Other versions can be on other albums.
    pub album: Option<AlbumRef>,
    pub disc_no: Option<u16>,
    pub track_no: Option<u16>,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    pub duration_ms: u32,
    pub cover: Option<CoverId>,
    /// Best first; the first one plays unless something speaks against it. Empty when no source has this song any more, so
    /// use `first()`.
    pub versions: Vec<TrackVersion>,
    pub state: TrackState,
    pub trim: Trim,
    pub bpm: Option<f32>,
    pub key: Option<MusicalKey>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtistRef {
    pub id: ArtistId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRef {
    pub id: AlbumId,
    pub title: String,
}

/// What the user did with a song.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackState {
    pub liked: bool,
    /// 1 to 5.
    pub rating: Option<u8>,
    pub play_count: u32,
    pub skip_count: u32,
    pub last_played_at: Option<UnixMs>,
    pub added_at: UnixMs,
}

/// One file, or one item of a server.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackVersion {
    pub id: VersionId,
    pub source: SourceId,
    /// How the source calls it.
    pub item: String,
    pub title: String,
    pub album: Option<AlbumRef>,
    pub format: AudioFormat,
    pub size_bytes: Option<u64>,
    pub availability: Availability,
    /// Masters differ in loudness, so every version has its own.
    pub gain: ReplayGain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Availability {
    Online,
    Local,
    Downloaded,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFormat {
    pub codec: Codec,
    pub sample_rate_hz: Option<u32>,
    pub bit_depth: Option<u8>,
    pub channels: Option<u8>,
    pub bitrate_kbps: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum Codec {
    Flac,
    Alac,
    Wav,
    Aiff,
    Mp3,
    Aac,
    HeAac,
    Opus,
    Vorbis,
    Other,
}

impl AudioFormat {
    pub fn is_lossless(&self) -> bool {
        matches!(self.codec, Codec::Flac | Codec::Alac | Codec::Wav | Codec::Aiff)
    }

    /// For comparing versions: higher sounds better. Lossless beats lossy, then resolution or bitrate decides, and the
    /// better codecs need less of it.
    pub fn rank(&self) -> u32 {
        const LOSSLESS: u32 = 1 << 31;
        if self.is_lossless() {
            let resolution =
                u32::from(self.bit_depth.unwrap_or(16)).saturating_mul(self.sample_rate_hz.unwrap_or(44_100));
            return LOSSLESS + resolution.min(LOSSLESS - 1);
        }
        let tenths = match self.codec {
            Codec::Opus => 16,
            Codec::Aac | Codec::HeAac | Codec::Vorbis => 13,
            _ => 10,
        };
        self.bitrate_kbps.unwrap_or(0).saturating_mul(tenths).min(LOSSLESS - 1)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGain {
    pub track_db: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_db: Option<f32>,
    pub album_peak: Option<f32>,
}

/// Where a song starts and ends when the user cut something off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trim {
    pub start_ms: u32,
    pub end_ms: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicalKey {
    /// 0 is C, 11 is B.
    pub pitch_class: u8,
    pub minor: bool,
}

impl MusicalKey {
    /// The name DJs use: neighbours on this wheel fit together. C major is `8B`, A minor `8A`.
    pub fn camelot(&self) -> String {
        let major = u32::from(self.pitch_class) + if self.minor { 3 } else { 0 };
        let fifths = major * 7 % 12;
        format!("{}{}", (fifths + 7) % 12 + 1, if self.minor { 'A' } else { 'B' })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    pub id: AlbumId,
    pub title: String,
    pub artist: Option<ArtistRef>,
    pub year: Option<u16>,
    pub cover: Option<CoverId>,
    pub track_count: u32,
    pub duration_ms: u64,
    pub compilation: bool,
    pub added_at: UnixMs,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub id: ArtistId,
    pub name: String,
    pub album_count: u32,
    pub track_count: u32,
    pub cover: Option<CoverId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    pub kind: PlaylistKind,
    pub track_count: u32,
    pub duration_ms: u64,
    pub cover: Option<CoverId>,
    pub source: Option<SourceId>,
    pub sync: SyncState,
    pub updated_at: UnixMs,
    /// Only for `Smart`.
    pub rules: Option<SmartRules>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum PlaylistKind {
    Manual,
    Smart,
    Mix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum SyncState {
    LocalOnly,
    Synced,
    Pending,
    Conflict,
}

/// How another device finds the same song.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchKey {
    pub mbid: Option<String>,
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    pub duration_s: u16,
}
