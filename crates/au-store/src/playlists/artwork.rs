//! Playlist artwork is local metadata and never changes the server sync state.

use au_contracts::engine::{PlaylistArtwork, SmartRules};
use au_contracts::error::CoreError;
use au_contracts::ids::{CoverId, PlaylistId, UnixMs};
use rusqlite::{OptionalExtension as _, params};

use super::{PlaylistRepo, not_found, playlist_exists};

impl PlaylistRepo {
    pub const PICTURE_PREFIX: &'static str = "playlist:custom:";

    /// One read for a whole shelf. Smart lists get their tracks from the engine's current selection.
    pub async fn artwork(&self, ids: Vec<PlaylistId>) -> Result<Vec<(PlaylistArtwork, Option<SmartRules>)>, CoreError> {
        self.db
            .read(move |conn| {
                let mut headers = conn.prepare(
                    "SELECT cover_id, first_cover, rules_json,
                       CASE WHEN source_id IS NULL OR base_json IS NULL THEN 0
                            WHEN json_valid(base_json) THEN coalesce(json_extract(base_json, '$.writable'), 0) = 0
                            ELSE 1 END
                     FROM playlists WHERE id = ?1",
                )?;
                let mut songs = conn.prepare(
                    "SELECT t.cover_id FROM playlist_items i JOIN tracks t ON t.id = i.track_id
                     WHERE i.playlist_id = ?1 AND +t.hidden = 0 ORDER BY i.rank LIMIT 4",
                )?;
                let mut result = Vec::with_capacity(ids.len());
                for id in ids {
                    let header = headers
                        .query_row([id.0], |row| {
                            let art = PlaylistArtwork {
                                id,
                                custom: row.get::<_, Option<i64>>(0)?.map(CoverId),
                                first_only: row.get(1)?,
                                tracks: Vec::new(),
                                read_only: row.get(3)?,
                            };
                            let rules = row.get::<_, Option<String>>(2)?;
                            Ok((art, rules.and_then(|json| serde_json::from_str(&json).ok())))
                        })
                        .optional()?;
                    let Some((mut art, rules)) = header else { continue };
                    if art.custom.is_none() && rules.is_none() {
                        art.tracks = songs
                            .query_map([id.0], |row| Ok(row.get::<_, Option<i64>>(0)?.map(CoverId)))?
                            .collect::<rusqlite::Result<_>>()?;
                    }
                    result.push((art, rules));
                }
                Ok(result)
            })
            .await
    }

    pub async fn set_artwork(
        &self,
        id: PlaylistId,
        first_only: bool,
        jpeg: Option<Vec<u8>>,
        now: UnixMs,
    ) -> Result<(), CoreError> {
        self.db
            .write::<Result<(), CoreError>>("set playlist artwork", move |tx| {
                if !playlist_exists(tx, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                let cover = if let Some(bytes) = jpeg {
                    // Source-less cover keys are unique across the entire library. The old
                    // picture stays live until the playlist points to its replacement.
                    tx.execute(
                        "INSERT INTO covers(cover_key) VALUES (?1 || hex(randomblob(16)))",
                        [Self::PICTURE_PREFIX],
                    )?;
                    let cover = tx.last_insert_rowid();
                    tx.execute(
                        "INSERT INTO playlist_pictures(cover_id, jpeg) VALUES (?1, ?2)",
                        params![cover, bytes],
                    )?;
                    Some(cover)
                } else {
                    None
                };
                tx.execute(
                    "UPDATE playlists SET cover_id = ?1, first_cover = ?2, updated_at = ?3 WHERE id = ?4",
                    params![cover, first_only, now, id.0],
                )?;
                Ok(Ok(()))
            })
            .await?
    }

    pub async fn picture(&self, id: CoverId) -> Result<Vec<u8>, CoreError> {
        self.db
            .read(move |conn| {
                conn.query_row(
                    "SELECT jpeg FROM playlist_pictures WHERE cover_id = ?1",
                    [id.0],
                    |row| row.get(0),
                )
                .optional()
            })
            .await?
            .ok_or_else(|| not_found("playlist picture"))
    }
}
