//! The parts of Jellyfin's replies this provider reads, in the PascalCase the server sends.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PublicSystemInfo {
    pub(crate) server_name: Option<String>,
    pub(crate) version: Option<String>,
    pub(crate) product_name: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct LoginRequest<'a> {
    pub(crate) username: &'a str,
    pub(crate) pw: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct AuthenticationResult {
    pub(crate) access_token: Option<String>,
    pub(crate) user: Option<UserDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct UserDto {
    pub(crate) id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ItemsResult {
    pub(crate) items: Vec<ItemDto>,
    pub(crate) total_record_count: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct ItemDto {
    pub(crate) overview: Option<String>,
    pub(crate) id: Option<String>,
    pub(crate) name: Option<String>,
    pub(crate) collection_type: Option<String>,
    pub(crate) album: Option<String>,
    pub(crate) album_artist: Option<String>,
    pub(crate) album_artists: Option<Vec<NameGuidPair>>,
    pub(crate) album_primary_image_tag: Option<String>,
    pub(crate) album_id: Option<String>,
    pub(crate) artists: Option<Vec<String>>,
    pub(crate) artist_items: Option<Vec<NameGuidPair>>,
    pub(crate) image_tags: Option<HashMap<String, String>>,
    pub(crate) index_number: Option<i32>,
    pub(crate) parent_index_number: Option<i32>,
    pub(crate) production_year: Option<i32>,
    pub(crate) genres: Option<Vec<String>>,
    pub(crate) run_time_ticks: Option<i64>,
    pub(crate) container: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) date_created: Option<String>,
    pub(crate) provider_ids: Option<HashMap<String, Option<String>>>,
    pub(crate) normalization_gain: Option<f32>,
    pub(crate) media_sources: Option<Vec<MediaSourceInfo>>,
    pub(crate) user_data: Option<UserItemData>,
    pub(crate) playlist_item_id: Option<String>,
    pub(crate) etag: Option<String>,
    pub(crate) can_delete: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct NameGuidPair {
    pub(crate) name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MediaSourceInfo {
    pub(crate) id: Option<String>,
    pub(crate) container: Option<String>,
    pub(crate) size: Option<i64>,
    pub(crate) bitrate: Option<i32>,
    pub(crate) run_time_ticks: Option<i64>,
    pub(crate) media_streams: Option<Vec<MediaStream>>,
    pub(crate) supports_direct_play: Option<bool>,
    pub(crate) supports_direct_stream: Option<bool>,
    pub(crate) supports_transcoding: Option<bool>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct MediaStream {
    #[serde(rename = "Type")]
    pub(crate) stream_type: Option<String>,
    pub(crate) codec: Option<String>,
    pub(crate) bit_rate: Option<i32>,
    pub(crate) sample_rate: Option<i32>,
    pub(crate) bit_depth: Option<i32>,
    pub(crate) channels: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct UserItemData {
    pub(crate) is_favorite: Option<bool>,
    pub(crate) play_count: Option<i32>,
    pub(crate) last_played_date: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct CreatePlaylistRequest<'a> {
    pub(crate) name: &'a str,
    pub(crate) ids: &'a [String],
    pub(crate) user_id: &'a str,
    pub(crate) media_type: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct UpdatePlaylistRequest<'a> {
    pub(crate) name: &'a str,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PlaylistCreationResult {
    pub(crate) id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PlaylistDto {
    pub(crate) shares: Option<Vec<PlaylistShare>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PlaylistShare {
    pub(crate) user_id: Option<String>,
    pub(crate) can_edit: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PlaybackProgressRequest<'a> {
    pub(crate) item_id: &'a str,
    pub(crate) play_session_id: &'a str,
    pub(crate) position_ticks: i64,
    pub(crate) is_paused: bool,
    pub(crate) play_method: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct PlaybackStopRequest<'a> {
    pub(crate) item_id: &'a str,
    pub(crate) play_session_id: &'a str,
    pub(crate) position_ticks: i64,
}
