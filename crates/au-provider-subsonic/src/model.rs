//! The pieces of a Subsonic JSON reply that Aurestia reads.

use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Envelope {
    #[serde(rename = "subsonic-response", alias = "subsonicResponse")]
    pub(crate) response: Reply,
}

#[derive(Deserialize)]
pub(crate) struct Reply {
    #[serde(rename = "musicFolders")]
    pub(crate) music_folders: Option<MusicFolders>,
    #[serde(rename = "artistInfo2")]
    pub(crate) artist_info: Option<ArtistInfo>,
    pub(crate) artists: Option<ArtistIndex>,
    #[serde(default)]
    pub(crate) status: String,
    #[serde(default)]
    pub(crate) error: Option<SubsonicError>,
    #[serde(rename = "type", default)]
    pub(crate) server_type: Option<String>,
    #[serde(rename = "serverVersion", default)]
    pub(crate) server_version: Option<String>,
    #[serde(rename = "openSubsonicExtensions", default, deserialize_with = "one_or_many")]
    pub(crate) open_subsonic_extensions: Vec<Extension>,
    #[serde(rename = "scanStatus", default)]
    pub(crate) scan_status: Option<ScanStatus>,
    #[serde(rename = "albumList2", default)]
    pub(crate) album_list2: Option<AlbumList2>,
    #[serde(default)]
    pub(crate) album: Option<Album>,
    #[serde(default)]
    pub(crate) song: Option<Song>,
    #[serde(rename = "searchResult3", default)]
    pub(crate) search_result3: Option<SearchResult3>,
    #[serde(rename = "transcodeDecision", default)]
    pub(crate) transcode_decision: Option<TranscodeDecision>,
    #[serde(rename = "lyricsList", default)]
    pub(crate) lyrics_list: Option<serde_json::Value>,
    #[serde(default)]
    pub(crate) playlists: Option<Playlists>,
    #[serde(default)]
    pub(crate) playlist: Option<Playlist>,
    #[serde(rename = "similarSongs2", default)]
    pub(crate) similar_songs2: Option<SimilarSongs>,
    #[serde(rename = "sonicMatch", default, deserialize_with = "one_or_many")]
    pub(crate) sonic_match: Vec<SonicMatch>,
}

#[derive(Deserialize)]
pub(crate) struct SubsonicError {
    #[serde(default)]
    pub(crate) code: i32,
}

#[derive(Deserialize)]
pub(crate) struct Extension {
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) versions: Vec<u32>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub(crate) struct ScanStatus {
    #[serde(default)]
    pub(crate) scanning: bool,
}

#[derive(Deserialize)]
pub(crate) struct AlbumList2 {
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) album: Vec<Album>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Album {
    #[serde(default)]
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) version: Option<String>,
    #[serde(default)]
    pub(crate) artist: Option<String>,
    #[serde(default)]
    pub(crate) artist_id: Option<String>,
    #[serde(default)]
    pub(crate) cover_art: Option<String>,
    #[serde(default)]
    pub(crate) song_count: u32,
    #[serde(default)]
    pub(crate) duration: u32,
    #[serde(default)]
    pub(crate) created: Option<String>,
    #[serde(default)]
    pub(crate) year: Option<i64>,
    #[serde(default)]
    pub(crate) genre: Option<String>,
    #[serde(default)]
    pub(crate) music_brainz_id: Option<String>,
    #[serde(default)]
    pub(crate) is_compilation: Option<bool>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) genres: Vec<ItemGenre>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) artists: Vec<Artist>,
    #[serde(default)]
    pub(crate) display_artist: Option<String>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) song: Vec<Song>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Song {
    #[serde(default)]
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) album: Option<String>,
    #[serde(default)]
    pub(crate) album_id: Option<serde_json::Value>,
    #[serde(default)]
    pub(crate) artist: Option<String>,
    #[serde(default)]
    pub(crate) track: Option<u32>,
    #[serde(default)]
    pub(crate) disc_number: Option<u32>,
    #[serde(default)]
    pub(crate) year: Option<i64>,
    #[serde(default)]
    pub(crate) genre: Option<String>,
    #[serde(default)]
    pub(crate) cover_art: Option<String>,
    #[serde(default)]
    pub(crate) size: Option<u64>,
    #[serde(default)]
    pub(crate) suffix: Option<String>,
    #[serde(default)]
    pub(crate) content_type: Option<String>,
    #[serde(default)]
    pub(crate) duration: Option<u32>,
    #[serde(default)]
    pub(crate) bit_rate: Option<u32>,
    #[serde(default)]
    pub(crate) bit_depth: Option<u32>,
    #[serde(default)]
    pub(crate) sampling_rate: Option<u32>,
    #[serde(default)]
    pub(crate) channel_count: Option<u32>,
    #[serde(default)]
    pub(crate) path: Option<String>,
    #[serde(default)]
    pub(crate) play_count: Option<u64>,
    #[serde(default)]
    pub(crate) created: Option<String>,
    #[serde(default)]
    pub(crate) starred: Option<String>,
    #[serde(default)]
    pub(crate) user_rating: Option<i64>,
    #[serde(default)]
    pub(crate) played: Option<String>,
    #[serde(default)]
    pub(crate) music_brainz_id: Option<String>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) genres: Vec<ItemGenre>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) artists: Vec<Artist>,
    #[serde(default)]
    pub(crate) display_artist: Option<String>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) album_artists: Vec<Artist>,
    #[serde(default)]
    pub(crate) display_album_artist: Option<String>,
    #[serde(default)]
    pub(crate) replay_gain: Option<ReplayGainJson>,
    #[serde(default)]
    pub(crate) media_type: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct ItemGenre {
    #[serde(default)]
    pub(crate) name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub(crate) struct Artist {
    pub(crate) id: Option<serde_json::Value>,
    #[serde(rename = "coverArt")]
    pub(crate) cover_art: Option<String>,
    #[serde(default)]
    pub(crate) name: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReplayGainJson {
    #[serde(default)]
    pub(crate) track_gain: Option<f32>,
    #[serde(default)]
    pub(crate) album_gain: Option<f32>,
    #[serde(default)]
    pub(crate) track_peak: Option<f32>,
    #[serde(default)]
    pub(crate) album_peak: Option<f32>,
}

#[derive(Deserialize)]
pub(crate) struct SearchResult3 {
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) artist: Vec<Artist>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) song: Vec<Song>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Playlist {
    #[serde(default)]
    pub(crate) id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) changed: Option<String>,
    #[serde(default)]
    pub(crate) readonly: Option<bool>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) entry: Vec<Song>,
}

#[derive(Deserialize)]
pub(crate) struct Playlists {
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) playlist: Vec<Playlist>,
}

#[derive(Deserialize)]
pub(crate) struct SimilarSongs {
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) song: Vec<Song>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SonicMatch {
    #[serde(default)]
    pub(crate) entry: Option<Song>,
    #[serde(default)]
    pub(crate) similarity: Option<f32>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranscodeDecision {
    #[serde(default)]
    pub(crate) can_direct_play: bool,
    #[serde(default)]
    pub(crate) can_transcode: bool,
    #[serde(default)]
    pub(crate) transcode_stream: Option<StreamDetails>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StreamDetails {
    #[serde(default)]
    pub(crate) container: Option<String>,
    #[serde(default)]
    pub(crate) codec: Option<String>,
    #[serde(default)]
    pub(crate) audio_bitrate: Option<u32>,
}

/// OpenSubsonic sometimes sends one object where the schema says array.
fn one_or_many<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Many<T> {
        // An empty array can deserialize as a positional struct with all fields defaulted.
        // Try the collection first so the end of a page never produces a phantom song.
        More(Vec<T>),
        One(T),
    }

    let value = Option::<Many<T>>::deserialize(deserializer)?;
    Ok(match value {
        None => Vec::new(),
        Some(Many::One(value)) => vec![value],
        Some(Many::More(values)) => values,
    })
}

#[derive(Deserialize)]
pub(crate) struct ArtistIndex {
    #[serde(default, deserialize_with = "one_or_many")]
    pub(crate) index: Vec<SearchResult3>,
}

#[derive(Deserialize)]
pub(crate) struct MusicFolders {
    #[serde(rename = "musicFolder", default, deserialize_with = "one_or_many")]
    pub(crate) folders: Vec<MusicFolder>,
}

#[derive(Deserialize)]
pub(crate) struct MusicFolder {
    pub(crate) id: serde_json::Value,
    pub(crate) name: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ArtistInfo {
    pub(crate) biography: Option<String>,
}
