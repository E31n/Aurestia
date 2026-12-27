//! What a song shows: the copy of its best visible version, and the rows that follow it.

use au_contracts::library::KeyedName;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::LibraryRepo;

/// The part of a version's `KeyedTrack` that does not have a column of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct VersionMeta {
    pub(super) sort_title: String,
    pub(super) reading: String,
    pub(super) artists: Vec<KeyedName>,
    #[serde(default)]
    pub(super) album_artist: Option<KeyedName>,
    pub(super) genres: Vec<String>,
    pub(super) mbid: Option<String>,
    pub(super) key: String,
}

pub(super) fn parse_meta(text: &str) -> rusqlite::Result<VersionMeta> {
    serde_json::from_str(text)
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(err)))
}

pub(super) fn encode_meta(meta: &VersionMeta) -> rusqlite::Result<String> {
    serde_json::to_string(meta).map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))
}

const BEST_SQL: &str = r#"
SELECT v.title, v.album_id, v.year, coalesce(nullif(v.duration_ms, 0), (
    SELECT other.duration_ms FROM track_versions other
    JOIN sources src ON src.id = other.source_id AND src.enabled
    WHERE other.track_id = v.track_id AND other.duration_ms > 0
    ORDER BY other.missing_since IS NOT NULL, src.kind = 'local' DESC, src.priority DESC, other.id
    LIMIT 1
), 0), v.cover_id, v.meta_json
FROM track_versions v
JOIN sources s ON s.id = v.source_id
WHERE v.track_id = ?1 AND s.enabled
ORDER BY v.missing_since IS NOT NULL,
    v.missing_since DESC,
    (s.kind = 'local' OR EXISTS(SELECT 1 FROM downloads d WHERE d.version_id = v.id AND d.state = 'done')) DESC,
    (CASE
        WHEN v.codec IN ('flac', 'alac', 'wav', 'aiff')
            THEN 2147483648 + min(ifnull(v.bit_depth, 16) * ifnull(v.sample_rate_hz, 44100), 2147483647)
        ELSE min(
            ifnull(v.bitrate_kbps, 0) * CASE v.codec
                WHEN 'opus' THEN 16
                WHEN 'aac' THEN 13
                WHEN 'heAac' THEN 13
                WHEN 'vorbis' THEN 13
                ELSE 10
            END,
            2147483647
        )
    END) DESC,
    s.priority DESC,
    v.id
LIMIT 1
"#;

/// Renews the copy of the best version of a switched-on source. With none left, the view `track_visibility` says
/// whether the song is hidden or was kept by the listener; its columns and search row stay for when a source comes back.
pub(super) fn renew(tx: &Transaction<'_>, track_id: i64) -> rusqlite::Result<()> {
    let best = tx
        .prepare_cached(BEST_SQL)?
        .query_row([track_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .optional()?;
    let Some((title, album_id, year, duration_ms, cover_id, meta_json)) = best else {
        tx.prepare_cached(
            "UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = ?1) WHERE id = ?1",
        )?
        .execute([track_id])?;
        return refresh_credits(tx, track_id);
    };
    let meta = parse_meta(&meta_json)?;
    let cover_id = match cover_id {
        Some(id) => Some(id),
        None => found_cover_id(tx, album_id, &meta)?,
    };
    let (album_title, album_sort) = match album_id {
        Some(id) => tx
            .prepare_cached("SELECT title, sort_title FROM albums WHERE id = ?1")?
            .query_row([id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
            .optional()?
            .unwrap_or((String::new(), String::new())),
        None => (String::new(), String::new()),
    };
    let mut artist_ids = Vec::with_capacity(meta.artists.len());
    for artist in &meta.artists {
        artist_ids.push(ensure_artist(tx, &artist.name, &artist.key)?);
    }
    let artist_sort = meta.artists.first().map(|artist| artist.name.as_str()).unwrap_or("");
    tx.prepare_cached(
        "UPDATE tracks SET title = ?1, sort_title = ?2, reading = ?3, album_id = ?4, duration_ms = ?5, year = ?6, \
         mbid = ?7, cover_id = ?8, match_key = iif(instr(match_key, '#'), match_key, ?9), hidden = 0, \
         artist_sort = ?10, album_sort = ?11 WHERE id = ?12",
    )?
    .execute(params![
        title,
        meta.sort_title,
        meta.reading,
        album_id,
        duration_ms,
        year,
        meta.mbid,
        cover_id,
        meta.key,
        artist_sort,
        album_sort,
        track_id,
    ])?;
    tx.prepare_cached("DELETE FROM track_artists WHERE track_id = ?1")?
        .execute([track_id])?;
    {
        let mut insert =
            tx.prepare_cached("INSERT INTO track_artists(track_id, position, artist_id) VALUES (?1, ?2, ?3)")?;
        for (position, artist_id) in artist_ids.iter().enumerate() {
            insert.execute(params![track_id, position as i64, artist_id])?;
        }
    }
    tx.prepare_cached("DELETE FROM track_genres WHERE track_id = ?1")?
        .execute([track_id])?;
    {
        let mut add_genre = tx.prepare_cached("INSERT OR IGNORE INTO genres(name) VALUES (?1)")?;
        let mut link = tx.prepare_cached(
            "INSERT OR IGNORE INTO track_genres(track_id, genre_id) SELECT ?1, id FROM genres WHERE name = ?2",
        )?;
        for genre in &meta.genres {
            add_genre.execute([genre])?;
            link.execute(params![track_id, genre])?;
        }
    }
    let artists_text = meta
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let genres_text = meta.genres.join(" ");
    tx.prepare_cached("DELETE FROM tracks_fts WHERE rowid = ?1")?
        .execute([track_id])?;
    tx.prepare_cached(
        "INSERT INTO tracks_fts(rowid, title, artists, album, genres, reading) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        track_id,
        title,
        artists_text,
        album_title,
        genres_text,
        meta.reading,
    ])?;
    refresh_credits(tx, track_id)
}

/// The cover found online for this album or albumless song, used when the best version has none.
fn found_cover_id(tx: &Transaction<'_>, album_id: Option<i64>, meta: &VersionMeta) -> rusqlite::Result<Option<i64>> {
    let key = match album_id {
        Some(id) => tx
            .prepare_cached("SELECT match_key FROM albums WHERE id = ?1")?
            .query_row([id], |row| row.get::<_, String>(0))
            .optional()?,
        None => Some(crate::media::song_cover_key(&meta.key)),
    };
    let Some(key) = key else {
        return Ok(None);
    };
    let cover: Option<Option<i64>> = tx
        .prepare_cached("SELECT cover_id FROM found_covers WHERE match_key = ?1")?
        .query_row([key.as_str()], |row| row.get(0))
        .optional()?;
    Ok(cover.flatten())
}

/// Runs in the same transaction as every change to a song's versions and displayed credits.
fn refresh_credits(tx: &Transaction<'_>, track_id: i64) -> rusqlite::Result<()> {
    tx.prepare_cached("DELETE FROM artist_credits WHERE track_id = ?1")?
        .execute([track_id])?;
    tx.prepare_cached("INSERT INTO artist_credits SELECT * FROM visible_credits WHERE track_id = ?1")?
        .execute([track_id])?;
    Ok(())
}

/// After a version left: show the next one, or go, unless the user has touched the song.
pub(super) fn tidy(tx: &Transaction<'_>, track_id: i64) -> rusqlite::Result<()> {
    let has_versions: bool = tx
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM track_versions WHERE track_id = ?1)")?
        .query_row([track_id], |row| row.get(0))?;
    if has_versions {
        return renew(tx, track_id);
    }
    tx.prepare_cached("UPDATE tracks SET hidden = 0 WHERE id = ?1")?
        .execute([track_id])?;
    tx.prepare_cached(
        "DELETE FROM tracks WHERE id = ?1 AND pin IS NULL AND trim_start_ms = 0 AND trim_end_ms IS NULL \
         AND NOT EXISTS(SELECT 1 FROM track_state WHERE track_id = ?1 AND (liked OR rating IS NOT NULL OR play_count)) \
         AND NOT EXISTS(SELECT 1 FROM bookmarks WHERE track_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM plays WHERE track_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM playlist_items WHERE track_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM queue_items WHERE track_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM lyrics WHERE track_id = ?1 AND origin = 'user')",
    )?
    .execute([track_id])?;
    refresh_credits(tx, track_id)
}

impl LibraryRepo {
    /// Renews one song inside a transaction owned by another repository.
    pub(crate) fn renew_track(tx: &Transaction<'_>, track_id: i64) -> rusqlite::Result<()> {
        renew(tx, track_id)
    }
}

/// Finds or makes the artist named by `key`.
pub(super) fn ensure_artist(tx: &Transaction<'_>, name: &str, key: &str) -> rusqlite::Result<i64> {
    let existing: Option<i64> = tx
        .prepare_cached("SELECT id FROM artists WHERE match_key = ?1")?
        .query_row([key], |row| row.get(0))
        .optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    tx.prepare_cached("INSERT INTO artists(name, sort_name, match_key) VALUES (?1, ?2, ?3)")?
        .execute(params![name, name, key])?;
    Ok(tx.last_insert_rowid())
}

/// Finds or makes the cover named by `key` for a source.
pub(super) fn ensure_cover(tx: &Transaction<'_>, source_id: i64, key: Option<&str>) -> rusqlite::Result<Option<i64>> {
    let Some(key) = key else {
        return Ok(None);
    };
    let existing: Option<i64> = tx
        .prepare_cached("SELECT id FROM covers WHERE source_id = ?1 AND cover_key = ?2")?
        .query_row(params![source_id, key], |row| row.get(0))
        .optional()?;
    if let Some(id) = existing {
        return Ok(Some(id));
    }
    tx.prepare_cached("INSERT INTO covers(source_id, cover_key) VALUES (?1, ?2)")?
        .execute(params![source_id, key])?;
    Ok(Some(tx.last_insert_rowid()))
}

pub(super) fn codec_str(codec: au_contracts::model::Codec) -> &'static str {
    use au_contracts::model::Codec;
    match codec {
        Codec::Flac => "flac",
        Codec::Alac => "alac",
        Codec::Wav => "wav",
        Codec::Aiff => "aiff",
        Codec::Mp3 => "mp3",
        Codec::Aac => "aac",
        Codec::HeAac => "heAac",
        Codec::Opus => "opus",
        Codec::Vorbis => "vorbis",
        // `Codec` is non-exhaustive; `Other` and anything newer read as other.
        _ => "other",
    }
}

pub(super) fn codec_from_str(text: &str) -> au_contracts::model::Codec {
    use au_contracts::model::Codec;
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

pub(super) fn audio_format(
    codec: &str,
    sample_rate_hz: Option<i64>,
    bit_depth: Option<i64>,
    channels: Option<i64>,
    bitrate_kbps: Option<i64>,
) -> au_contracts::model::AudioFormat {
    au_contracts::model::AudioFormat {
        codec: codec_from_str(codec),
        sample_rate_hz: sample_rate_hz.and_then(|value| u32::try_from(value).ok()),
        bit_depth: bit_depth.and_then(|value| u8::try_from(value).ok()),
        channels: channels.and_then(|value| u8::try_from(value).ok()),
        bitrate_kbps: bitrate_kbps.and_then(|value| u32::try_from(value).ok()),
    }
}
