//! Cover rows: where a cover comes from, its content hash and its palette.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{CoverId, SourceId, TrackId};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;

/// One row of `covers`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverRecord {
    pub id: CoverId,
    pub source: Option<SourceId>,
    pub cover_key: String,
    pub content_hash: Option<String>,
    pub palette_json: Option<String>,
}

pub(super) fn raw_cover(row: &rusqlite::Row<'_>) -> rusqlite::Result<CoverRecord> {
    let source: Option<i64> = row.get(1)?;
    Ok(CoverRecord {
        id: CoverId(row.get(0)?),
        source: source.map(SourceId),
        cover_key: row.get(2)?,
        content_hash: row.get(3)?,
        palette_json: row.get(4)?,
    })
}

fn not_found(what: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("no such {what}"))
}

impl MediaRepo {
    /// The original artwork key for a managed plugin. Keys are private unless
    /// the caller recognizes a specific provider's public artwork format.
    pub fn plugin_cover_key(
        &self,
        track: TrackId,
        plugin: &'static str,
    ) -> BoxFut<'static, Result<Option<String>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT c.cover_key FROM tracks t
                     JOIN covers c ON c.id = t.cover_id
                     JOIN sources s ON s.id = c.source_id
                     WHERE t.id = ?1 AND t.hidden = 0 AND s.kind = 'httpPlugin'
                       AND json_extract(s.options_json, '$.plugin') = ?2",
                    params![track.0, plugin],
                    |row| row.get(0),
                )
                .optional()
            })
            .await
        })
    }

    /// One cover row.
    pub fn cover(&self, id: CoverId) -> BoxFut<'static, Result<Option<CoverRecord>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT id, source_id, cover_key, content_hash, palette_json FROM covers WHERE id = ?1",
                    [id.0],
                    raw_cover,
                )
                .optional()
            })
            .await
        })
    }

    /// The cover of a source's key, if there is one.
    pub fn cover_by_key(&self, source: SourceId, key: &str) -> BoxFut<'static, Result<Option<CoverId>, CoreError>> {
        let db = self.db.clone();
        let key = key.to_owned();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT id FROM covers WHERE source_id = ?1 AND cover_key = ?2",
                    params![source.0, key],
                    |row| Ok(CoverId(row.get(0)?)),
                )
                .optional()
            })
            .await
        })
    }

    /// Finds or makes the cover row for a source's key.
    pub fn ensure_cover(&self, source: SourceId, key: &str) -> BoxFut<'static, Result<CoverId, CoreError>> {
        let db = self.db.clone();
        let key = key.to_owned();
        Box::pin(async move {
            db.write::<Result<CoverId, CoreError>>("media.ensure_cover", move |tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sources WHERE id = ?1)",
                    [source.0],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(Err(not_found("source")));
                }
                let existing: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM covers WHERE source_id = ?1 AND cover_key = ?2",
                        params![source.0, key],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(id) = existing {
                    return Ok(Ok(CoverId(id)));
                }
                tx.execute(
                    "INSERT INTO covers(source_id, cover_key) VALUES (?1, ?2)",
                    params![source.0, key],
                )?;
                Ok(Ok(CoverId(tx.last_insert_rowid())))
            })
            .await?
        })
    }

    /// Saves the content hash of a cover.
    pub fn set_cover_hash(&self, id: CoverId, hash: Option<&str>) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let hash = hash.map(str::to_owned);
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("media.set_cover_hash", move |tx| {
                let changed = tx.execute("UPDATE covers SET content_hash = ?1 WHERE id = ?2", params![hash, id.0])?;
                if changed == 0 {
                    return Ok(Err(not_found("cover")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Saves the colour palette of a cover.
    pub fn set_cover_palette(&self, id: CoverId, palette_json: Option<&str>) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let palette_json = palette_json.map(str::to_owned);
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("media.set_cover_palette", move |tx| {
                let changed = tx.execute(
                    "UPDATE covers SET palette_json = ?1 WHERE id = ?2",
                    params![palette_json, id.0],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("cover")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }
}
