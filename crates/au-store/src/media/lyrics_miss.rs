//! "Not found" lyrics lookups, remembered for 14 days so they are not asked again too soon.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::lyrics::LyricsOrigin;
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;
use super::lyrics::{MISS_FORMAT, origin_text, refresh_fts};

/// How long a "not found" lyrics lookup is remembered before trying again.
pub const LYRICS_MISS_TTL_MS: UnixMs = 14 * 24 * 60 * 60 * 1000;

impl MediaRepo {
    /// Remembers that a lookup found nothing. It expires after 14 days.
    pub fn mark_lyrics_not_found(
        &self,
        track: TrackId,
        origin: &LyricsOrigin,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let origin = origin.clone();
        Box::pin(async move {
            let origin = origin_text(&origin)?;
            db.write::<Result<(), CoreError>>("media.mark_lyrics_not_found", move |tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
                    [track.0],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such track")));
                }
                let found: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM lyrics WHERE track_id = ?1 AND origin = ?2 AND format <> ?3)",
                    params![track.0, origin, MISS_FORMAT],
                    |row| row.get(0),
                )?;
                if found {
                    tx.execute(
                        "DELETE FROM lyrics WHERE track_id = ?1 AND origin = ?2 AND format = ?3",
                        params![track.0, origin, MISS_FORMAT],
                    )?;
                    return Ok(Ok(()));
                }
                tx.execute(
                    "INSERT INTO lyrics(track_id, origin, lang, format, body, chosen, offset_ms, fetched_at) \
                     VALUES (?1, ?2, '', ?3, '', 0, 0, ?4) \
                     ON CONFLICT(track_id, origin, lang) DO UPDATE SET format = excluded.format, body = '', \
                     lines = '', chosen = 0, offset_ms = 0, fetched_at = excluded.fetched_at",
                    params![track.0, origin, MISS_FORMAT, now],
                )?;
                refresh_fts(tx, track.0)?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Whether a recent lookup found nothing and is still fresh. An expired miss is removed and answers `false`.
    pub fn lyrics_not_found(
        &self,
        track: TrackId,
        origin: &LyricsOrigin,
        now: UnixMs,
    ) -> BoxFut<'static, Result<bool, CoreError>> {
        let db = self.db.clone();
        let origin = origin.clone();
        Box::pin(async move {
            let origin = origin_text(&origin)?;
            db.write::<bool>("media.lyrics_not_found", move |tx| {
                let fetched: Option<i64> = tx
                    .query_row(
                        "SELECT fetched_at FROM lyrics WHERE track_id = ?1 AND origin = ?2 \
                         AND lang = '' AND format = ?3",
                        params![track.0, origin, MISS_FORMAT],
                        |row| row.get(0),
                    )
                    .optional()?;
                let Some(fetched) = fetched else {
                    return Ok(false);
                };
                if now.saturating_sub(fetched) < LYRICS_MISS_TTL_MS {
                    return Ok(true);
                }
                tx.execute(
                    "DELETE FROM lyrics WHERE track_id = ?1 AND origin = ?2 AND lang = '' AND format = ?3",
                    params![track.0, origin, MISS_FORMAT],
                )?;
                Ok(false)
            })
            .await
        })
    }

    /// Removes every miss that is 14 days old or older. Answers how many went.
    pub fn expire_lyrics_not_found(&self, now: UnixMs) -> BoxFut<'static, Result<u64, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<u64>("media.expire_lyrics_not_found", move |tx| {
                let cutoff = now.saturating_sub(LYRICS_MISS_TTL_MS);
                let removed = tx.execute(
                    "DELETE FROM lyrics WHERE format = ?1 AND fetched_at <= ?2",
                    params![MISS_FORMAT, cutoff],
                )?;
                Ok(u64::try_from(removed).unwrap_or(u64::MAX))
            })
            .await
        })
    }
}
