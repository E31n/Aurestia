//! Like translations, adjustments are private rows keyed by track and content.
//! They never compete with the actual lyrics for selection or indexing.

use au_contracts::error::CoreError;
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::lyrics::LyricsOrigin;
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;
use super::lyrics::origin_text;

impl MediaRepo {
    /// Offset and speed change for this version, falling back to pre-drift offsets.
    pub fn lyrics_timing(
        &self,
        track: TrackId,
        key: String,
        origin: &LyricsOrigin,
        lang: Option<&str>,
    ) -> BoxFut<'static, Result<(i32, i32), CoreError>> {
        let origin = origin_text(origin);
        let lang = lang.unwrap_or_default().to_owned();
        let db = self.db.clone();
        Box::pin(async move {
            let origin = origin?;
            db.read(move |conn| {
                conn.query_row(
                    "SELECT offset_ms, body, 0 AS priority FROM lyrics WHERE track_id = ?1 AND origin = 'timing' AND lang = ?2 \
                     UNION ALL SELECT offset_ms, '0', 1 FROM lyrics WHERE track_id = ?1 AND origin = ?3 AND lang = ?4 \
                     ORDER BY priority LIMIT 1",
                    params![track.0, key, origin, lang],
                    |row| {
                        let offset = i32::try_from(row.get::<_, i64>(0)?).unwrap_or_default();
                        let drift = row.get::<_, String>(1)?.parse::<i32>().unwrap_or_default();
                        Ok((offset, drift.clamp(-50, 50)))
                    },
                )
                .optional()
                .map(Option::unwrap_or_default)
            })
            .await
        })
    }

    pub fn save_lyrics_timing(
        &self,
        track: TrackId,
        key: String,
        offset_ms: i32,
        drift_percent: i32,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        self.db.write("media.save_lyrics_timing", move |tx| {
            // A saved reset also overrides any legacy offset on the source row.
            tx.execute(
                "INSERT INTO lyrics(track_id, origin, lang, format, body, offset_ms, fetched_at) \
                 VALUES (?1, 'timing', ?2, 'percent', ?3, ?4, ?5) \
                 ON CONFLICT(track_id, origin, lang) DO UPDATE SET body = excluded.body, \
                 offset_ms = excluded.offset_ms, fetched_at = excluded.fetched_at",
                params![track.0, key, drift_percent.clamp(-50, 50).to_string(), offset_ms, now],
            )?;
            Ok(())
        })
    }
}
