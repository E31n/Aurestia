//! What the store says about one version. The store has no reader for a version by id yet, so this is the one query
//! until it does.

use std::collections::BTreeMap;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::model::Codec;
use au_store::db::Db;
use serde::Deserialize;

#[derive(Clone, Debug)]
pub(crate) struct VersionInfo {
    pub(crate) version: VersionId,
    pub(crate) track: TrackId,
    pub(crate) source: SourceId,
    pub(crate) item: String,
    pub(crate) title: String,
    pub(crate) artist: String,
    pub(crate) album: String,
    pub(crate) track_no: Option<u16>,
    pub(crate) disc_no: Option<u16>,
    pub(crate) codec: Codec,
    pub(crate) size_bytes: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    #[serde(default)]
    album_artist: Option<Name>,
    #[serde(default)]
    artists: Vec<Name>,
}

#[derive(Deserialize)]
struct Name {
    name: String,
}

struct Raw {
    track: i64,
    source: i64,
    item: String,
    title: String,
    meta_json: String,
    album: Option<String>,
    disc_no: Option<i64>,
    track_no: Option<i64>,
    codec: String,
    size_bytes: Option<i64>,
    primary_artist: Option<String>,
}

const QUERY: &str = "SELECT v.track_id, v.source_id, v.item, \
    COALESCE(NULLIF(v.title, ''), t.title), v.meta_json, al.title, v.disc_no, v.track_no, v.codec, v.size_bytes, \
    (SELECT a.name FROM track_artists ta JOIN artists a ON a.id = ta.artist_id \
     WHERE ta.track_id = v.track_id ORDER BY ta.position LIMIT 1), v.id \
    FROM track_versions v JOIN tracks t ON t.id = v.track_id LEFT JOIN albums al ON al.id = v.album_id \
    WHERE v.id IN (SELECT value FROM json_each(?1))";

/// One version's metadata, or `None` when the version is gone.
pub(crate) fn lookup(
    db: &Db,
    version: VersionId,
) -> au_contracts::rt::BoxFut<'static, Result<Option<VersionInfo>, CoreError>> {
    let db = db.clone();
    Box::pin(async move { Ok(lookup_many(&db, &[version.0]).await?.remove(&version)) })
}

pub(super) async fn lookup_many(db: &Db, ids: &[i64]) -> Result<BTreeMap<VersionId, VersionInfo>, CoreError> {
    let ids =
        serde_json::to_string(ids).map_err(|_| CoreError::new(ErrorCode::Internal, "could not encode download IDs"))?;
    db.read(move |conn| {
        let mut stmt = conn.prepare_cached(QUERY)?;
        let mut rows = stmt.query([ids])?;
        let mut versions = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let version = VersionId(row.get(11)?);
            let raw = Raw {
                track: row.get(0)?,
                source: row.get(1)?,
                item: row.get(2)?,
                title: row.get(3)?,
                meta_json: row.get(4)?,
                album: row.get(5)?,
                disc_no: row.get(6)?,
                track_no: row.get(7)?,
                codec: row.get(8)?,
                size_bytes: row.get(9)?,
                primary_artist: row.get(10)?,
            };
            versions.insert(version, build(version, raw));
        }
        Ok(versions)
    })
    .await
}

fn build(version: VersionId, raw: Raw) -> VersionInfo {
    let meta = serde_json::from_str::<Meta>(&raw.meta_json).ok();
    let album_artist = meta
        .as_ref()
        .and_then(|meta| meta.album_artist.as_ref())
        .map(|name| name.name.trim())
        .filter(|name| !name.is_empty());
    let first_artist = meta.as_ref().and_then(|meta| {
        meta.artists
            .iter()
            .map(|name| name.name.trim())
            .find(|name| !name.is_empty())
    });
    let fallback_artist = raw
        .primary_artist
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let artist = album_artist
        .or(first_artist)
        .or(fallback_artist)
        .unwrap_or("Unknown Artist");
    let title = raw.title.trim();
    let title = if title.is_empty() { "Unknown Title" } else { title };
    let album = raw.album.as_deref().map(str::trim).filter(|album| !album.is_empty());
    VersionInfo {
        version,
        track: TrackId(raw.track),
        source: SourceId(raw.source),
        item: raw.item,
        title: title.to_owned(),
        artist: artist.to_owned(),
        album: album.unwrap_or("Unknown Album").to_owned(),
        track_no: raw.track_no.and_then(|value| u16::try_from(value).ok()),
        disc_no: raw.disc_no.and_then(|value| u16::try_from(value).ok()),
        codec: parse_codec(&raw.codec),
        size_bytes: raw.size_bytes.and_then(|value| u64::try_from(value).ok()),
    }
}

fn parse_codec(text: &str) -> Codec {
    match text {
        "flac" => Codec::Flac,
        "alac" => Codec::Alac,
        "wav" => Codec::Wav,
        "aiff" => Codec::Aiff,
        "mp3" => Codec::Mp3,
        "aac" => Codec::Aac,
        "heAac" | "he-aac" | "heaac" => Codec::HeAac,
        "opus" => Codec::Opus,
        "vorbis" => Codec::Vorbis,
        _ => Codec::Other,
    }
}
