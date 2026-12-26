//! Covers found online, remembered by the album or song they belong to.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, CoverId, TrackId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, Transaction, params};

use super::MediaRepo;
use crate::library::LibraryRepo;

/// A "not found" cover lookup is remembered for 30 days.
pub const FOUND_COVER_TTL_MS: UnixMs = 30 * 24 * 60 * 60 * 1000;

/// One album or albumless song whose cover is still missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingCover {
    pub match_key: String,
    pub album: Option<AlbumId>,
    pub track: Option<TrackId>,
    pub artist: String,
    pub album_title: String,
    pub title: String,
    pub year: Option<u16>,
    pub mbid: Option<String>,
    pub duration_ms: Option<u32>,
    pub added_at: UnixMs,
}

/// What `found_covers` remembers for one key: a picture, or a recent miss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundCover {
    pub cover: Option<CoverId>,
    pub url: Option<String>,
    pub searched_at: UnixMs,
}

pub(crate) fn song_cover_key(track_key: &str) -> String {
    format!("song:{track_key}")
}

const ALBUMS_SQL: &str = r#"
SELECT a.id, a.title, a.year, a.mbid, a.added_at, a.match_key,
       coalesce(nullif(ar.name, ''),
                (SELECT ar2.name FROM artist_credits ac JOIN artists ar2 ON ar2.id = ac.artist_id
                 WHERE ac.album_id = a.id AND ac.position = 0 ORDER BY ac.track_id LIMIT 1),
                '')
FROM albums a
LEFT JOIN artists ar ON ar.id = a.artist_id
WHERE EXISTS (
    SELECT 1 FROM track_versions v
    JOIN sources s ON s.id = v.source_id AND s.enabled = 1
    JOIN tracks t ON t.id = v.track_id AND +t.hidden = 0
    WHERE v.album_id = a.id
)
AND (
    SELECT t.cover_id FROM track_versions v
    JOIN sources s ON s.id = v.source_id AND s.enabled = 1
    JOIN tracks t ON t.id = v.track_id AND +t.hidden = 0
    WHERE v.album_id = a.id
    ORDER BY (v.missing_since IS NOT NULL), ifnull(v.disc_no, 1), (v.track_no IS NULL), v.track_no, v.track_id, v.id
    LIMIT 1
) IS NULL
AND NOT EXISTS (
    SELECT 1 FROM found_covers fc
    WHERE fc.match_key = a.match_key AND (fc.cover_id IS NOT NULL OR fc.searched_at > ?1)
)
ORDER BY a.added_at DESC, a.id DESC
"#;

const SONGS_SQL: &str = r#"
SELECT t.id, t.title, t.year, t.added_at,
       CASE WHEN instr(t.match_key, '#') > 0
            THEN substr(t.match_key, 1, instr(t.match_key, '#') - 1)
            ELSE t.match_key END AS base_key,
       coalesce((SELECT ar.name FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
                 WHERE ta.track_id = t.id ORDER BY ta.position LIMIT 1), ''),
       t.duration_ms
FROM tracks t
WHERE +t.hidden = 0 AND t.album_id IS NULL AND t.cover_id IS NULL
  AND EXISTS (
      SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled = 1
      WHERE v.track_id = t.id
  )
  AND NOT EXISTS (
      SELECT 1 FROM found_covers fc
      WHERE fc.match_key = ('song:' || CASE WHEN instr(t.match_key, '#') > 0
                                            THEN substr(t.match_key, 1, instr(t.match_key, '#') - 1)
                                            ELSE t.match_key END)
        AND (fc.cover_id IS NOT NULL OR fc.searched_at > ?1)
  )
ORDER BY t.added_at DESC, t.id DESC
"#;

const TRACK_TARGET_SQL: &str = r#"
SELECT t.album_id,
       a.title,
       a.year,
       a.mbid,
       a.match_key,
       coalesce(nullif(aar.name, ''),
                (SELECT ar2.name FROM artist_credits ac JOIN artists ar2 ON ar2.id = ac.artist_id
                 WHERE ac.album_id = a.id AND ac.position = 0 ORDER BY ac.track_id LIMIT 1),
                ''),
       t.title,
       t.year,
       CASE WHEN instr(t.match_key, '#') > 0
            THEN substr(t.match_key, 1, instr(t.match_key, '#') - 1)
            ELSE t.match_key END AS base_key,
       coalesce((SELECT ar.name FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id
                 WHERE ta.track_id = t.id ORDER BY ta.position LIMIT 1), ''),
       t.duration_ms,
       t.added_at,
       t.cover_id
FROM tracks t
LEFT JOIN albums a ON a.id = t.album_id
LEFT JOIN artists aar ON aar.id = a.artist_id
WHERE t.id = ?1 AND +t.hidden = 0
"#;

impl MediaRepo {
    /// Albums and albumless songs that show no cover and were not looked up within the last 30 days.
    pub fn albums_without_cover(&self, now: UnixMs) -> BoxFut<'static, Result<Vec<MissingCover>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let cutoff = now.saturating_sub(FOUND_COVER_TTL_MS);
                let mut missing = Vec::new();
                {
                    let mut stmt = conn.prepare_cached(ALBUMS_SQL)?;
                    let rows = stmt.query_map([cutoff], |row| {
                        let year: Option<i64> = row.get(2)?;
                        Ok(MissingCover {
                            album: Some(AlbumId(row.get(0)?)),
                            track: None,
                            album_title: row.get(1)?,
                            year: year.and_then(|value| u16::try_from(value).ok()),
                            mbid: row.get(3)?,
                            added_at: row.get(4)?,
                            match_key: row.get(5)?,
                            artist: row.get(6)?,
                            title: String::new(),
                            duration_ms: None,
                        })
                    })?;
                    for row in rows {
                        missing.push(row?);
                    }
                }
                {
                    let mut stmt = conn.prepare_cached(SONGS_SQL)?;
                    let rows = stmt.query_map([cutoff], |row| {
                        let id: i64 = row.get(0)?;
                        let year: Option<i64> = row.get(2)?;
                        let base_key: String = row.get(4)?;
                        let duration: i64 = row.get(6)?;
                        Ok(MissingCover {
                            track: Some(TrackId(id)),
                            album: None,
                            title: row.get(1)?,
                            year: year.and_then(|value| u16::try_from(value).ok()),
                            added_at: row.get(3)?,
                            match_key: song_cover_key(&base_key),
                            artist: row.get(5)?,
                            album_title: String::new(),
                            mbid: None,
                            duration_ms: u32::try_from(duration).ok(),
                        })
                    })?;
                    let mut seen = BTreeSet::new();
                    for row in rows {
                        let item = row?;
                        if seen.insert(item.match_key.clone()) {
                            missing.push(item);
                        }
                    }
                }
                missing.sort_by(|a, b| b.added_at.cmp(&a.added_at).then_with(|| a.match_key.cmp(&b.match_key)));
                Ok(missing)
            })
            .await
        })
    }

    /// Cover lookup metadata for one track (its album key if it has one, else its song key),
    /// paired with whether the track currently lacks a displayed cover.
    pub fn track_cover_target(
        &self,
        track: TrackId,
    ) -> BoxFut<'static, Result<Option<(MissingCover, bool)>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(TRACK_TARGET_SQL, [track.0], |row| {
                    let album_id: Option<i64> = row.get(0)?;
                    let album_title: Option<String> = row.get(1)?;
                    let album_year: Option<i64> = row.get(2)?;
                    let album_mbid: Option<String> = row.get(3)?;
                    let album_key: Option<String> = row.get(4)?;
                    let album_artist: String = row.get(5)?;
                    let title: String = row.get(6)?;
                    let track_year: Option<i64> = row.get(7)?;
                    let base_key: String = row.get(8)?;
                    let track_artist: String = row.get(9)?;
                    let duration_ms: i64 = row.get(10)?;
                    let added_at: i64 = row.get(11)?;
                    let cover_id: Option<i64> = row.get(12)?;

                    let (match_key, album, track_opt, artist, album_title, year, mbid, duration_ms) =
                        if let (Some(aid), Some(akey)) = (album_id, album_key) {
                            let artist = if album_artist.is_empty() {
                                track_artist
                            } else {
                                album_artist
                            };
                            let year = album_year.or(track_year).and_then(|value| u16::try_from(value).ok());
                            (
                                akey,
                                Some(AlbumId(aid)),
                                None,
                                artist,
                                album_title.unwrap_or_default(),
                                year,
                                album_mbid,
                                None,
                            )
                        } else {
                            let year = track_year.and_then(|value| u16::try_from(value).ok());
                            (
                                song_cover_key(&base_key),
                                None,
                                Some(track),
                                track_artist,
                                String::new(),
                                year,
                                None,
                                u32::try_from(duration_ms).ok(),
                            )
                        };

                    Ok((
                        MissingCover {
                            match_key,
                            album,
                            track: track_opt,
                            artist,
                            album_title,
                            title,
                            year,
                            mbid,
                            duration_ms,
                            added_at,
                        },
                        cover_id.is_none(),
                    ))
                })
                .optional()
            })
            .await
        })
    }

    /// What is remembered for this album or song key, found or not.
    pub fn found_cover(&self, match_key: &str) -> BoxFut<'static, Result<Option<FoundCover>, CoreError>> {
        let db = self.db.clone();
        let key = match_key.to_owned();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT fc.cover_id, c.cover_key, fc.searched_at FROM found_covers fc \
                     LEFT JOIN covers c ON c.id = fc.cover_id WHERE fc.match_key = ?1",
                    [key.as_str()],
                    |row| {
                        let cover: Option<i64> = row.get(0)?;
                        Ok(FoundCover {
                            cover: cover.map(CoverId),
                            url: row.get(1)?,
                            searched_at: row.get(2)?,
                        })
                    },
                )
                .optional()
            })
            .await
        })
    }

    /// Which keys remember this cover, when it is a found cover.
    pub fn found_cover_keys(&self, cover: CoverId) -> BoxFut<'static, Result<Vec<String>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt =
                    conn.prepare_cached("SELECT match_key FROM found_covers WHERE cover_id = ?1 ORDER BY match_key")?;
                let rows = stmt.query_map([cover.0], |row| row.get(0))?;
                rows.collect()
            })
            .await
        })
    }

    /// Saves a found cover link for a key and fills the empty covers of its songs.
    pub fn save_found_cover(
        &self,
        match_key: &str,
        url: &str,
        now: UnixMs,
    ) -> BoxFut<'static, Result<CoverId, CoreError>> {
        let db = self.db.clone();
        let key = match_key.to_owned();
        let link = url.to_owned();
        Box::pin(async move {
            if key.is_empty() || !link.starts_with("https://") || link.len() <= "https://".len() {
                return Err(CoreError::new(
                    ErrorCode::InvalidInput,
                    "a found cover needs a key and an https link",
                ));
            }
            db.write::<Result<CoverId, CoreError>>("media.save_found_cover", move |tx| {
                let cover_id = ensure_found_cover(tx, &link)?;
                let old: Option<Option<i64>> = tx
                    .prepare_cached("SELECT cover_id FROM found_covers WHERE match_key = ?1")?
                    .query_row([key.as_str()], |row| row.get(0))
                    .optional()?;
                tx.prepare_cached(
                    "INSERT INTO found_covers(match_key, cover_id, searched_at) VALUES (?1, ?2, ?3) \
                     ON CONFLICT(match_key) DO UPDATE SET cover_id = excluded.cover_id, \
                     searched_at = excluded.searched_at",
                )?
                .execute(params![key.as_str(), cover_id, now])?;
                renew_tracks(tx, &key)?;
                if let Some(Some(old)) = old
                    && old != cover_id
                {
                    delete_cover_if_unused(tx, old)?;
                }
                Ok(Ok(CoverId(cover_id)))
            })
            .await?
        })
    }

    /// Remembers that a search found nothing, unless a cover is already saved.
    pub fn mark_cover_not_found(&self, match_key: &str, now: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let key = match_key.to_owned();
        Box::pin(async move {
            db.write("media.mark_cover_not_found", move |tx| {
                let existing: Option<Option<i64>> = tx
                    .prepare_cached("SELECT cover_id FROM found_covers WHERE match_key = ?1")?
                    .query_row([key.as_str()], |row| row.get(0))
                    .optional()?;
                match existing {
                    None => {
                        tx.prepare_cached(
                            "INSERT INTO found_covers(match_key, cover_id, searched_at) VALUES (?1, NULL, ?2)",
                        )?
                        .execute(params![key.as_str(), now])?;
                    }
                    Some(None) => {
                        tx.prepare_cached("UPDATE found_covers SET searched_at = ?2 WHERE match_key = ?1")?
                            .execute(params![key.as_str(), now])?;
                    }
                    Some(Some(_)) => {}
                }
                Ok(())
            })
            .await
        })
    }

    /// Forgets a saved link, so the album or song shows no cover from it and is looked up again.
    pub fn forget_found_cover(&self, match_key: &str) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let key = match_key.to_owned();
        Box::pin(async move {
            db.write("media.forget_found_cover", move |tx| {
                let old: Option<i64> = tx
                    .prepare_cached("SELECT cover_id FROM found_covers WHERE match_key = ?1")?
                    .query_row([key.as_str()], |row| row.get(0))
                    .optional()?
                    .flatten();
                tx.prepare_cached("DELETE FROM found_covers WHERE match_key = ?1")?
                    .execute([key.as_str()])?;
                renew_tracks(tx, &key)?;
                if let Some(old) = old {
                    delete_cover_if_unused(tx, old)?;
                }
                Ok(())
            })
            .await
        })
    }
}

fn ensure_found_cover(tx: &Transaction<'_>, url: &str) -> rusqlite::Result<i64> {
    let existing: Option<i64> = tx
        .prepare_cached("SELECT id FROM covers WHERE source_id IS NULL AND cover_key = ?1 LIMIT 1")?
        .query_row([url], |row| row.get(0))
        .optional()?;
    if let Some(id) = existing {
        return Ok(id);
    }
    tx.prepare_cached("INSERT INTO covers(source_id, cover_key) VALUES (NULL, ?1)")?
        .execute([url])?;
    Ok(tx.last_insert_rowid())
}

fn renew_tracks(tx: &Transaction<'_>, key: &str) -> rusqlite::Result<()> {
    for track in tracks_for_key(tx, key)? {
        LibraryRepo::renew_track(tx, track)?;
    }
    Ok(())
}

fn tracks_for_key(tx: &Transaction<'_>, key: &str) -> rusqlite::Result<Vec<i64>> {
    if let Some(song) = key.strip_prefix("song:") {
        let mut stmt = tx.prepare_cached(
            "SELECT id FROM tracks WHERE album_id IS NULL AND \
             (CASE WHEN instr(match_key, '#') > 0 THEN substr(match_key, 1, instr(match_key, '#') - 1) \
             ELSE match_key END) = ?1",
        )?;
        let rows = stmt.query_map([song], |row| row.get(0))?;
        rows.collect()
    } else {
        let mut stmt =
            tx.prepare_cached("SELECT id FROM tracks WHERE album_id IN (SELECT id FROM albums WHERE match_key = ?1)")?;
        let rows = stmt.query_map([key], |row| row.get(0))?;
        rows.collect()
    }
}

fn delete_cover_if_unused(tx: &Transaction<'_>, cover_id: i64) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "DELETE FROM covers WHERE id = ?1 AND source_id IS NULL \
         AND NOT EXISTS(SELECT 1 FROM found_covers WHERE cover_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM tracks WHERE cover_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM albums WHERE cover_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM artists WHERE cover_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM track_versions WHERE cover_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM artist_credits WHERE cover_id = ?1) \
         AND NOT EXISTS(SELECT 1 FROM playlists WHERE cover_id = ?1)",
    )?
    .execute([cover_id])?;
    Ok(())
}
