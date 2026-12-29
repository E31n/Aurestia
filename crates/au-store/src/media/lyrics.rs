//! Stored lyrics, their choice, their offset and the search index.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, Transaction, params};

use super::MediaRepo;
use super::text::{WordLine, read_lines, write_lines};

pub(super) const MISS_FORMAT: &str = "notFound";

/// One stored lyrics row. `format` says how `body` is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredLyrics {
    pub track: TrackId,
    pub origin: LyricsOrigin,
    pub lang: Option<String>,
    pub format: LyricsFormat,
    pub body: String,
    /// The lines of `body` as `au-lyrics` read them. The search looks at these.
    pub lines: Vec<WordLine>,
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
    lines: String,
    chosen: bool,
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
        lines: row.get(5)?,
        chosen: row.get(6)?,
        offset_ms: row.get(7)?,
        fetched_at: row.get(8)?,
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
        lines: read_lines(&raw.lines)
            .map(|(start_ms, text)| WordLine {
                start_ms,
                text: text.to_owned(),
            })
            .collect(),
        chosen: raw.chosen,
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

/// Puts the chosen lyrics of a song into the search, in place of what was there.
pub(super) fn refresh_fts(tx: &Transaction<'_>, track: i64) -> rusqlite::Result<()> {
    tx.execute("DELETE FROM lyrics_fts WHERE rowid = ?1", [track])?;
    let lines: Option<String> = tx
        .query_row(
            "SELECT lines FROM lyrics WHERE track_id = ?1 AND chosen AND lines <> ''",
            [track],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(lines) = lines {
        let text: Vec<&str> = read_lines(&lines).map(|(_, text)| text).collect();
        tx.execute(
            "INSERT INTO lyrics_fts(rowid, body) VALUES (?1, ?2)",
            params![track, text.join("\n")],
        )?;
    }
    Ok(())
}

/// Moves what the user wrote for the song `gone` to `keep`, which it is joined with. Own lyrics stay chosen before
/// others, and those of `keep` before those of `gone`.
pub(crate) fn move_own_lyrics(tx: &Transaction<'_>, keep: i64, gone: i64) -> rusqlite::Result<()> {
    let chosen_own: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM lyrics WHERE track_id = ?1 AND origin = 'user' AND chosen)",
        [keep],
        |row| row.get(0),
    )?;
    if chosen_own {
        tx.execute("UPDATE lyrics SET chosen = 0 WHERE track_id = ?1", [gone])?;
    }
    tx.execute(
        "UPDATE OR IGNORE lyrics SET track_id = ?1 WHERE track_id = ?2 AND origin IN ('user', 'timing')",
        params![keep, gone],
    )?;
    tx.execute(
        "UPDATE lyrics SET chosen = 0 WHERE track_id = ?1 AND origin <> 'user' \
         AND EXISTS(SELECT 1 FROM lyrics own WHERE own.track_id = ?1 AND own.origin = 'user' AND own.chosen)",
        [keep],
    )?;
    refresh_fts(tx, keep)
}

impl MediaRepo {
    /// Every stored lyrics row of a track, the chosen one first.
    pub fn lyrics(&self, track: TrackId) -> BoxFut<'static, Result<Vec<StoredLyrics>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let rows = db
                .read(move |conn| {
                    let mut stmt = conn.prepare(
                        "SELECT track_id, origin, lang, format, body, lines, chosen, offset_ms, fetched_at \
                         FROM lyrics WHERE track_id = ?1 AND format <> ?2 AND origin NOT IN ('translation', 'timing') \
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
                        "SELECT track_id, origin, lang, format, body, lines, chosen, offset_ms, fetched_at \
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

    /// Replacements keep the choice, but only identical lyrics inherit a legacy offset.
    /// The search changes in the same transaction.
    pub fn save_lyrics(&self, lyrics: StoredLyrics) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let track = lyrics.track.0;
            let origin = origin_text(&lyrics.origin)?;
            let format = format_text(lyrics.format)?;
            let lang = lyrics.lang.unwrap_or_default();
            let chosen = lyrics.chosen;
            let offset_ms = i64::from(lyrics.offset_ms);
            let body = lyrics.body;
            let lines = write_lines(&lyrics.lines);
            let fetched_at = lyrics.fetched_at;
            db.write::<Result<(), CoreError>>("media.save_lyrics", move |tx| {
                let exists: bool =
                    tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)", [track], |row| {
                        row.get(0)
                    })?;
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such track")));
                }
                if chosen {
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
                    "INSERT INTO lyrics(track_id, origin, lang, format, body, lines, chosen, offset_ms, fetched_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                     ON CONFLICT(track_id, origin, lang) DO UPDATE SET format = excluded.format, \
                     offset_ms = CASE WHEN body = excluded.body AND format = excluded.format \
                                      THEN offset_ms ELSE excluded.offset_ms END, \
                     body = excluded.body, lines = excluded.lines, chosen = max(chosen, excluded.chosen), \
                     fetched_at = excluded.fetched_at",
                    params![track, origin, lang, format, body, lines, chosen, offset_ms, fetched_at],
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

    /// Clears lookup and search rows. Translations and version-specific timing survive a refetch.
    pub fn clear_lyrics(&self, track: TrackId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<()>("media.clear_lyrics", move |tx| {
                tx.execute(
                    "DELETE FROM lyrics WHERE track_id = ?1 AND origin NOT IN ('translation', 'timing')",
                    [track.0],
                )?;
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
