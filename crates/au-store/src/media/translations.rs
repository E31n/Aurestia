//! Translation rows never participate in choosing, indexing or offsetting the original words.

use au_contracts::error::CoreError;
use au_contracts::ids::{TrackId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;

impl MediaRepo {
    /// A slot names a target language and a fingerprint of the source lines.
    pub fn translation(&self, track: TrackId, slot: String) -> BoxFut<'static, Result<Option<String>, CoreError>> {
        self.db.read(move |conn| {
            conn.query_row(
                "SELECT body FROM lyrics WHERE track_id = ?1 AND origin = 'translation' AND lang = ?2",
                params![track.0, slot],
                |row| row.get(0),
            )
            .optional()
        })
    }

    pub fn save_translation(
        &self,
        track: TrackId,
        slot: String,
        json: String,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        self.db.write("media.save_translation", move |tx| {
            tx.execute(
                "INSERT INTO lyrics(track_id, origin, lang, format, body, fetched_at) \
                 VALUES (?1, 'translation', ?2, 'json', ?3, ?4) \
                 ON CONFLICT(track_id, origin, lang) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
                params![track.0, slot, json, now],
            )?;
            Ok(())
        })
    }

    // A single quota for all songs, including across restarts. The private key is outside SettingKey,
    // so SettingsRepo never exposes it as an editable preference.
    pub fn translation_resume_at(&self) -> BoxFut<'static, Result<Option<UnixMs>, CoreError>> {
        self.db.read(|conn| {
            conn.query_row(
                "SELECT CAST(value_json AS INTEGER) FROM settings WHERE key = 'internal.myMemoryResumeAt'",
                [],
                |row| row.get(0),
            )
            .optional()
        })
    }

    pub fn defer_translation(&self, until: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        self.db.write("media.defer_translation", move |tx| {
            tx.execute(
                "INSERT INTO settings(key, value_json) VALUES ('internal.myMemoryResumeAt', ?1) \
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                [until.to_string()],
            )?;
            Ok(())
        })
    }
}
