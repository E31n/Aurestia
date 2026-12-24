//! Stored lyrics, their choice, their offset and the search index.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, Transaction, params};

use super::MediaRepo;
use super::text::searchable_text;

pub(super) const MISS_FORMAT: &str = "notFound";

/// One stored lyrics row. `format` says how `body` is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredLyrics {
    pub track: TrackId,
    pub origin: LyricsOrigin,
    pub lang: Option<String>,
    pub format: LyricsFormat,
    pub body: String,
    pub chosen: bool,
    pub offset_ms: i32,
    pub fetched_at: UnixMs,
}

struct RawLyrics {
    track: i64,
    origin: String,
    lang: String,
    format: String,
    body: String,
    chosen: i64,
    offset_ms: i64,
    fetched_at: i64,
}

fn raw_lyrics(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawLyrics> {
    Ok(RawLyrics {
        track: row.get(0)?,
        origin: row.get(1)?,
        lang: row.get(2)?,
        format: row.get(3)?,
        body: row.get(4)?,
        chosen: row.get(5)?,
        offset_ms: row.get(6)?,
        fetched_at: row.get(7)?,
    })
}

fn parse_raw(raw: RawLyrics) -> Result<StoredLyrics, CoreError> {
    let format = parse_format(&raw.format)?;
    let origin = parse_origin(&raw.origin)?;
    Ok(StoredLyrics {
        track: TrackId(raw.track),
        origin,
        lang: if raw.lang.is_empty() { None } else { Some(raw.lang) },
        format,
        body: raw.body,
        chosen: raw.chosen != 0,
        offset_ms: i32::try_from(raw.offset_ms).unwrap_or(0),
        fetched_at: raw.fetched_at,
    })
}

fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

fn corrupt(message: &str) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, message)
}

pub(super) fn origin_text(origin: &LyricsOrigin) -> Result<String, CoreError> {
    match origin {
        LyricsOrigin::Embedded => Ok("embedded".to_owned()),
        LyricsOrigin::Sidecar => Ok("sidecar".to_owned()),
        LyricsOrigin::Server { source } => {
            let source = source.0;
            Ok(format!("server:{source}"))
        }
        LyricsOrigin::Lrclib => Ok("lrclib".to_owned()),
        LyricsOrigin::User => Ok("user".to_owned()),
        _ => Err(invalid("unknown lyrics origin")),
    }
}

fn parse_origin(text: &str) -> Result<LyricsOrigin, CoreError> {
    if let Some(rest) = text.strip_prefix("server:") {
        let source = rest
            .parse::<i64>()
            .map_err(|_| corrupt("stored lyrics have an unknown origin"))?;
        return Ok(LyricsOrigin::Server {
            source: SourceId(source),
        });
    }
    match text {
        "embedded" => Ok(LyricsOrigin::Embedded),
        "sidecar" => Ok(LyricsOrigin::Sidecar),
        "lrclib" => Ok(LyricsOrigin::Lrclib),
        "user" => Ok(LyricsOrigin::User),
        _ => Err(corrupt("stored lyrics have an unknown origin")),
    }
}

fn format_text(format: LyricsFormat) -> Result<&'static str, CoreError> {
    match format {
        LyricsFormat::Plain => Ok("plain"),
        LyricsFormat::Lrc => Ok("lrc"),
        LyricsFormat::EnhancedLrc => Ok("enhancedLrc"),
        LyricsFormat::Ttml => Ok("ttml"),
        LyricsFormat::LyricsFile => Ok("lyricsFile"),
        LyricsFormat::Structured => Ok("structured"),
        _ => Err(invalid("unknown lyrics format")),
    }
}

fn parse_format(text: &str) -> Result<LyricsFormat, CoreError> {
    match text {
        "plain" => Ok(LyricsFormat::Plain),
        "lrc" => Ok(LyricsFormat::Lrc),
        "enhancedLrc" => Ok(LyricsFormat::EnhancedLrc),
        "ttml" => Ok(LyricsFormat::Ttml),
        "lyricsFile" => Ok(LyricsFormat::LyricsFile),
        "structured" => Ok(LyricsFormat::Structured),
        _ => Err(corrupt("stored lyrics have an unknown format")),
    }
}

pub(super) fn refresh_fts(tx: &Transaction<'_>, track: i64) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM lyrics_fts WHERE rowid = ?1", [track])?;
    let chosen: Option<(String, String)> = tx
        .query_row(
            "SELECT format, body FROM lyrics WHERE track_id = ?1 AND chosen = 1 AND format <> ?2 \
             ORDER BY fetched_at DESC, origin, lang LIMIT 1",
            params![track, MISS_FORMAT],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((format, body)) = chosen {
        let text = searchable_text(&format, &body);
        let text = text.trim();
        if !text.is_empty() {
            tx.execute(
                "INSERT INTO lyrics_fts(rowid, body) VALUES (?1, ?2)",
                params![track, text],
            )?;
        }
    }
    Ok(())
}

impl MediaRepo {
    /// Every stored lyrics row of a track, the chosen one first.
    pub fn lyrics(&self, track: TrackId) -> BoxFut<'static, Result<Vec<StoredLyrics>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let rows = db
                .read(move |conn| {
                    let mut stmt = conn.prepare(
                        "SELECT track_id, origin, lang, format, body, chosen, offset_ms, fetched_at \
                         FROM lyrics WHERE track_id = ?1 AND format <> ?2 \
                         ORDER BY chosen DESC, fetched_at DESC, origin, lang",
                    )?;
                    let rows = stmt.query_map(params![track.0, MISS_FORMAT], raw_lyrics)?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                })
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(parse_raw(row)?);
            }
            Ok(out)
        })
    }

    /// The chosen lyrics of a track, if any.
    pub fn chosen_lyrics(&self, track: TrackId) -> BoxFut<'static, Result<Option<StoredLyrics>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let raw = db
                .read(move |conn| {
                    conn.query_row(
                        "SELECT track_id, origin, lang, format, body, chosen, offset_ms, fetched_at \
                         FROM lyrics WHERE track_id = ?1 AND chosen = 1 AND format <> ?2 \
                         ORDER BY fetched_at DESC, origin, lang LIMIT 1",
                        params![track.0, MISS_FORMAT],
                        raw_lyrics,
                    )
                    .optional()
                })
                .await?;
            raw.map(parse_raw).transpose()
        })
    }

    /// Saves lyrics, replacing the row with the same track, origin and language. The chosen row and the search index
    /// change in the same transaction. Replacing a chosen row keeps it chosen unless `chosen` is set.
    pub fn save_lyrics(&self, lyrics: StoredLyrics) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let track = lyrics.track.0;
            let origin = origin_text(&lyrics.origin)?;
            let format = format_text(lyrics.format)?;
            let lang = lyrics.lang.unwrap_or_default();
            let chosen = if lyrics.chosen { 1i64 } else { 0i64 };
            let offset_ms = i64::from(lyrics.offset_ms);
            let body = lyrics.body;
            let fetched_at = lyrics.fetched_at;
            db.write::<Result<(), CoreError>>("media.save_lyrics", move |tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
                    [track],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such track")));
                }
                if chosen != 0 {
                    tx.execute(
                        "UPDATE lyrics SET chosen = 0 WHERE track_id = ?1 AND (origin <> ?2 OR lang <> ?3)",
                        params![track, origin, lang],
                    )?;
                }
                tx.execute(
                    "DELETE FROM lyrics WHERE track_id = ?1 AND origin = ?2 AND format = ?3",
                    params![track, origin, MISS_FORMAT],
                )?;
                tx.execute(
                    "INSERT INTO lyrics(track_id, origin, lang, format, body, chosen, offset_ms, fetched_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                     ON CONFLICT(track_id, origin, lang) DO UPDATE SET format = excluded.format, \
                     body = excluded.body, chosen = CASE WHEN excluded.chosen = 1 THEN 1 ELSE chosen END, \
                     fetched_at = excluded.fetched_at",
                    params![track, origin, lang, format, body, chosen, offset_ms, fetched_at],
                )?;
                refresh_fts(tx, track)?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Makes one stored row the chosen one. The search index changes in the same transaction.
    pub fn choose_lyrics(
        &self,
        track: TrackId,
        origin: &LyricsOrigin,
        lang: Option<&str>,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let origin = origin.clone();
        let lang = lang.unwrap_or("").to_owned();
        Box::pin(async move {
            let origin = origin_text(&origin)?;
            db.write::<Result<(), CoreError>>("media.choose_lyrics", move |tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM lyrics WHERE track_id = ?1 AND origin = ?2 AND lang = ?3 \
                     AND format <> ?4)",
                    params![track.0, origin, lang, MISS_FORMAT],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such lyrics")));
                }
                tx.execute(
                    "UPDATE lyrics SET chosen = CASE WHEN origin = ?2 AND lang = ?3 THEN 1 ELSE 0 END \
                     WHERE track_id = ?1",
                    params![track.0, origin, lang],
                )?;
                refresh_fts(tx, track.0)?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Removes one stored row. If it was chosen the search index loses the track in the same transaction.
    pub fn remove_lyrics(
        &self,
        track: TrackId,
        origin: &LyricsOrigin,
        lang: Option<&str>,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let origin = origin.clone();
        let lang = lang.unwrap_or("").to_owned();
        Box::pin(async move {
            let origin = origin_text(&origin)?;
            db.write::<()>("media.remove_lyrics", move |tx| {
                tx.execute(
                    "DELETE FROM lyrics WHERE track_id = ?1 AND origin = ?2 AND lang = ?3",
                    params![track.0, origin, lang],
                )?;
                refresh_fts(tx, track.0)?;
                Ok(())
            })
            .await
        })
    }

    /// Removes every lyrics row of a track and its search entry.
    pub fn clear_lyrics(&self, track: TrackId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<()>("media.clear_lyrics", move |tx| {
                tx.execute("DELETE FROM lyrics WHERE track_id = ?1", [track.0])?;
                refresh_fts(tx, track.0)?;
                Ok(())
            })
            .await
        })
    }

    /// Sets the display offset of one stored row.
    pub fn set_lyrics_offset(
        &self,
        track: TrackId,
        origin: &LyricsOrigin,
        lang: Option<&str>,
        offset_ms: i32,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let origin = origin.clone();
        let lang = lang.unwrap_or("").to_owned();
        Box::pin(async move {
            let origin = origin_text(&origin)?;
            db.write::<Result<(), CoreError>>("media.set_lyrics_offset", move |tx| {
                let changed = tx.execute(
                    "UPDATE lyrics SET offset_ms = ?1 WHERE track_id = ?2 AND origin = ?3 AND lang = ?4",
                    params![i64::from(offset_ms), track.0, origin, lang],
                )?;
                if changed == 0 {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such lyrics")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

}
