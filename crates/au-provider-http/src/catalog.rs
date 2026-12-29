//! ASP tracks share one mapper across lookup, search and the change feed.

use std::collections::BTreeSet;

use au_contracts::engine::LiveHit;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::lyrics::RawLyrics;
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::{Capabilities, RemoteTrack, SimilarItem};
use au_net::http::Method;
use serde::Deserialize;

use crate::HttpPluginProvider;
use crate::client::Client;
use crate::limits::{MAX_ITEMS, text, valid_cursor, valid_id};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Track {
    pub id: String,
    #[serde(default)]
    video: bool,
    title: String,
    artists: Option<Vec<String>>,
    album: Option<String>,
    album_artist: Option<String>,
    disc_no: Option<u16>,
    track_no: Option<u16>,
    year: Option<u16>,
    genres: Option<Vec<String>>,
    duration_ms: Option<u32>,
    cover_url: Option<String>,
    codec: Option<String>,
    bitrate_kbps: Option<u32>,
    mbid_recording: Option<String>,
    mbid_album: Option<String>,
    liked: Option<bool>,
    rating: Option<u8>,
    play_count: Option<u32>,
    last_played_at: Option<UnixMs>,
    added_at: Option<UnixMs>,
    modified_at: Option<UnixMs>,
    compilation: Option<bool>,
}

#[derive(Deserialize)]
struct Collection {
    tracks: Vec<Track>,
}

#[derive(Deserialize)]
struct Search {
    items: Vec<Track>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
struct Items<T> {
    items: Vec<T>,
}

#[derive(Deserialize)]
struct Match {
    id: String,
    score: f32,
}

pub(crate) fn audio_format(codec: Option<String>, bitrate_kbps: Option<u32>) -> AudioFormat {
    let codec = codec
        .filter(|s| s.len() <= 32)
        .and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok())
        .unwrap_or(Codec::Other);
    AudioFormat {
        codec,
        bitrate_kbps,
        sample_rate_hz: None,
        bit_depth: None,
        channels: None,
    }
}

fn names(values: Option<Vec<String>>) -> Vec<String> {
    values
        .unwrap_or_default()
        .iter()
        .take(128)
        .map(|name| text(name))
        .collect()
}

impl Track {
    pub fn into_remote(self, client: &Client) -> Result<RemoteTrack, CoreError> {
        if !valid_id(&self.id) {
            return Err(client.corrupt());
        }
        let cover_key = self
            .cover_url
            .as_deref()
            .map(|raw| client.media_url(raw).map(|url| url.to_string()))
            .transpose()?;
        Ok(RemoteTrack {
            item: self.id,
            title: text(&self.title),
            artists: names(self.artists),
            album: self.album.as_deref().map(text),
            album_artist: self.album_artist.as_deref().map(text),
            disc_no: self.disc_no,
            track_no: self.track_no,
            year: self.year,
            genres: names(self.genres),
            duration_ms: self.duration_ms.unwrap_or_default(),
            format: audio_format(self.codec, self.bitrate_kbps),
            size_bytes: None,
            path: None,
            cover_key,
            mbid_recording: self.mbid_recording.as_deref().map(text),
            mbid_album: self.mbid_album.as_deref().map(text),
            gain: ReplayGain::default(),
            liked: self.liked,
            rating: self.rating,
            play_count: self.play_count,
            last_played_at: self.last_played_at,
            added_at: self.added_at,
            modified_at: self.modified_at,
            compilation: self.compilation,
        })
    }
}

impl HttpPluginProvider {
    /// Look up a single plugin item without adding it to the library.
    pub async fn track(&self, id: &str) -> Result<RemoteTrack, CoreError> {
        let track: Track = self.client.get(&["tracks", id]).await?;
        if track.id != id {
            return Err(self.client.corrupt());
        }
        track.into_remote(&self.client)
    }

    /// Tracks in the album, in plugin order.
    pub async fn album(&self, id: &str) -> Result<Vec<RemoteTrack>, CoreError> {
        self.collection("albums", id).await
    }

    /// Tracks by this artist, in plugin order.
    pub async fn artist(&self, id: &str) -> Result<Vec<RemoteTrack>, CoreError> {
        self.collection("artists", id).await
    }

    async fn collection(&self, resource: &str, id: &str) -> Result<Vec<RemoteTrack>, CoreError> {
        let reply: Collection = self.client.get(&[resource, id]).await?;
        reply.tracks.into_iter().map(|t| t.into_remote(&self.client)).collect()
    }

    pub(crate) async fn search_hits(
        &self,
        query: &str,
        limit: u32,
        songs_only: bool,
    ) -> Result<Vec<LiveHit>, CoreError> {
        self.require(Capabilities::LIVE_SEARCH)?;
        let mut remaining = (limit as usize).min(MAX_ITEMS);
        let mut out = Vec::new();
        let mut cursor = String::new();
        let mut seen = BTreeSet::new();
        let mut budget = 16 * 1024 * 1024_usize;
        while remaining > 0 {
            if seen.len() >= 32 || !valid_cursor(&cursor) || !seen.insert(cursor.clone()) {
                return Err(self.client.corrupt());
            }
            let mut req = self.client.request(Method::Get, &["search"])?;
            req.url
                .query_pairs_mut()
                .append_pair("q", query)
                .append_pair("limit", &remaining.to_string())
                .append_pair("cursor", &cursor);
            if songs_only && self.video_search {
                req.url.query_pairs_mut().append_pair("songsOnly", "1");
            }
            let response = self.client.send(req).await?;
            budget = budget
                .checked_sub(response.body.len())
                .ok_or_else(|| self.client.corrupt())?;
            let page: Search = self.client.decode(&response)?;
            for track in page.items.into_iter().take(remaining) {
                if !songs_only || !track.video {
                    out.push(LiveHit {
                        video: track.video,
                        track: track.into_remote(&self.client)?,
                        known: None,
                    });
                }
                remaining -= 1;
            }
            let Some(next) = page.cursor.filter(|s| !s.is_empty()) else {
                break;
            };
            cursor = next;
        }
        Ok(out)
    }

    pub(crate) async fn similar_items(&self, item: &str, limit: u32) -> Result<Vec<SimilarItem>, CoreError> {
        self.require(Capabilities::SIMILAR)?;
        let mut req = self.client.request(Method::Get, &["similar", item])?;
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit = (limit as usize).min(MAX_ITEMS);
        req.url.query_pairs_mut().append_pair("limit", &limit.to_string());
        let reply: Items<Match> = self.client.json(req).await?;
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for entry in reply.items {
            if !valid_id(&entry.id) || !entry.score.is_finite() {
                return Err(self.client.corrupt());
            }
            if seen.insert(entry.id.clone()) {
                out.push(SimilarItem {
                    item: entry.id,
                    score: entry.score,
                });
                if out.len() == limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub(crate) async fn raw_lyrics(&self, item: &str) -> Result<Vec<RawLyrics>, CoreError> {
        self.require(Capabilities::LYRICS)?;
        let reply: Items<RawLyrics> = match self.client.get(&["lyrics", item]).await {
            Err(error) if error.code == ErrorCode::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut items = reply.items;
        if items.len() > 64 {
            return Err(self.client.corrupt());
        }
        for lyrics in &mut items {
            if lyrics.body.len() > 1024 * 1024 {
                return Err(self.client.corrupt());
            }
            lyrics.lang = lyrics.lang.as_deref().map(text);
            // Preserve line boundaries and timing syntax for the lyrics reader.
            lyrics
                .body
                .retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\r' | '\t'));
        }
        Ok(items)
    }
}
