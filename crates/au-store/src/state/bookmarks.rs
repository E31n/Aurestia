//! Places and parts the user marked in a song.

use au_contracts::engine::Bookmark;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{BookmarkId, TrackId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::StateRepo;

impl StateRepo {
    /// Marks of one song, or of every song. In start order.
    pub fn bookmarks(&self, track: Option<TrackId>) -> BoxFut<'static, Result<Vec<Bookmark>, CoreError>> {
        Box::pin(async move {
            self.db
                .read(move |conn| {
                    let mut stmt = conn.prepare(
                        "SELECT id, track_id, start_ms, end_ms, label, note, created_at FROM bookmarks \
                         WHERE ?1 IS NULL OR track_id = ?1 ORDER BY track_id, start_ms, id",
                    )?;
                    let rows = stmt.query_map([track.map(|track| track.0)], |row| {
                        Ok(Bookmark {
                            id: BookmarkId(row.get(0)?),
                            track: TrackId(row.get(1)?),
                            start_ms: row.get(2)?,
                            end_ms: row.get(3)?,
                            label: row.get(4)?,
                            note: row.get(5)?,
                            created_at: row.get(6)?,
                        })
                    })?;
                    let mut items = Vec::new();
                    for row in rows {
                        items.push(row?);
                    }
                    Ok(items)
                })
                .await
        })
    }

    /// Adds a bookmark to a song. `end_ms: None` marks a place.
    pub fn add_bookmark(
        &self,
        track: TrackId,
        start_ms: u32,
        end_ms: Option<u32>,
        label: String,
        note: String,
        at: UnixMs,
    ) -> BoxFut<'static, Result<BookmarkId, CoreError>> {
        Box::pin(async move {
            if end_ms.is_some_and(|end| end <= start_ms) {
                return Err(CoreError::new(
                    ErrorCode::InvalidInput,
                    "the end of a bookmark must be after its start",
                ));
            }
            self.db
                .write("state.add_bookmark", move |tx| {
                    let exists = tx
                        .query_row("SELECT 1 FROM tracks WHERE id = ?1", [track.0], |_| Ok(()))
                        .optional()?;
                    if exists.is_none() {
                        let id = track.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("track {id} does not exist"),
                        )));
                    }
                    tx.execute(
                        "INSERT INTO bookmarks(track_id, start_ms, end_ms, label, note, created_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![track.0, start_ms, end_ms, label, note, at],
                    )?;
                    Ok(Ok(BookmarkId(tx.last_insert_rowid())))
                })
                .await?
        })
    }

    /// Changes a bookmark's label and note.
    pub fn edit_bookmark(
        &self,
        id: BookmarkId,
        label: String,
        note: String,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("state.edit_bookmark", move |tx| {
                    let changed = tx.execute(
                        "UPDATE bookmarks SET label = ?1, note = ?2 WHERE id = ?3",
                        params![label, note, id.0],
                    )?;
                    if changed == 0 {
                        let id = id.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("bookmark {id} does not exist"),
                        )));
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// Removes a bookmark.
    pub fn remove_bookmark(&self, id: BookmarkId) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("state.remove_bookmark", move |tx| {
                    let changed = tx.execute("DELETE FROM bookmarks WHERE id = ?1", [id.0])?;
                    if changed == 0 {
                        let id = id.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("bookmark {id} does not exist"),
                        )));
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }
}
