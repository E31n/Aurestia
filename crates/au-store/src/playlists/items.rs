//! Reading and changing the entries of a playlist.

use au_contracts::error::CoreError;
use au_contracts::ids::{PlaylistId, TrackId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{Connection, OptionalExtension, params};

use super::ranks::{between, spread};
use super::{
    PlaylistItem, PlaylistPage, PlaylistRepo, corrupted, not_found, playlist_exists, track_exists,
};

impl PlaylistRepo {
    /// A page of visible entries, in playlist order.
    pub fn items(
        &self,
        id: PlaylistId,
        offset: u32,
        limit: u32,
    ) -> BoxFut<'static, Result<PlaylistPage, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read::<Result<PlaylistPage, CoreError>>(move |conn| {
                if !playlist_exists(conn, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                let total: u32 = conn.query_row(
                    "SELECT COUNT(*) FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = ?1 AND t.hidden = 0",
                    [id.0],
                    |row| row.get(0),
                )?;
                let mut stmt = conn.prepare(
                    "SELECT pi.rank, pi.track_id, pi.added_at FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = ?1 AND t.hidden = 0 ORDER BY pi.rank LIMIT ?2 OFFSET ?3",
                )?;
                let rows = stmt.query_map(params![id.0, limit, offset], |row| {
                    Ok(PlaylistItem {
                        rank: row.get(0)?,
                        track: TrackId(row.get(1)?),
                        added_at: row.get(2)?,
                    })
                })?;
                let items = rows.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(Ok(PlaylistPage { items, total }))
            })
            .await?
        })
    }

    /// Every entry in playlist order, hidden songs included. For sync.
    pub fn all_items(&self, id: PlaylistId) -> BoxFut<'static, Result<Vec<PlaylistItem>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read::<Result<Vec<PlaylistItem>, CoreError>>(move |conn| {
                if !playlist_exists(conn, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                let mut stmt = conn.prepare(
                    "SELECT rank, track_id, added_at FROM playlist_items WHERE playlist_id = ?1 ORDER BY rank",
                )?;
                let rows = stmt.query_map([id.0], |row| {
                    Ok(PlaylistItem {
                        rank: row.get(0)?,
                        track: TrackId(row.get(1)?),
                        added_at: row.get(2)?,
                    })
                })?;
                let items = rows.collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(Ok(items))
            })
            .await?
        })
    }

    /// Inserts one track at `index`, clamped to the end.
    pub fn insert_at(
        &self,
        id: PlaylistId,
        index: u32,
        track: TrackId,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        self.insert_many_at(id, index, std::slice::from_ref(&track), now)
    }

    /// Inserts tracks at `index` in order, clamped to the end.
    pub fn insert_many_at(
        &self,
        id: PlaylistId,
        index: u32,
        tracks: &[TrackId],
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let tracks = tracks.to_vec();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("insert playlist items", move |tx| {
                if !playlist_exists(tx, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                for track in &tracks {
                    if !track_exists(tx, *track)? {
                        return Ok(Err(not_found("track")));
                    }
                }
                if tracks.is_empty() {
                    return Ok(Ok(()));
                }
                let mut position = if index == 0 {
                    0
                } else {
                    let count: i64 = tx.query_row(
                        "SELECT COUNT(*) FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = ?1 AND t.hidden = 0",
                        [id.0],
                        |row| row.get(0),
                    )?;
                    usize::try_from(index)
                        .unwrap_or(usize::MAX)
                        .min(usize::try_from(count).unwrap_or(usize::MAX))
                };
                let mut low = if position == 0 {
                    None
                } else {
                    visible_rank(tx, id, position - 1)?
                };
                let mut high = visible_rank(tx, id, position)?;
                {
                    let mut insert = tx.prepare(
                        "INSERT INTO playlist_items(playlist_id, rank, track_id, added_at) VALUES (?1, ?2, ?3, ?4)",
                    )?;
                    for track in &tracks {
                        let mut rank = between(low.as_deref(), high.as_deref());
                        if rank.is_none() {
                            rebalance(tx, id)?;
                            low = if position == 0 {
                                None
                            } else {
                                visible_rank(tx, id, position - 1)?
                            };
                            high = visible_rank(tx, id, position)?;
                            rank = between(low.as_deref(), high.as_deref());
                        }
                        let Some(rank) = rank else {
                            return Err(corrupted("could not place a playlist item between its neighbours"));
                        };
                        insert.execute(params![id.0, rank, track.0, now])?;
                        low = Some(rank);
                        position += 1;
                    }
                }
                tx.execute("UPDATE playlists SET updated_at = ?1 WHERE id = ?2", params![now, id.0])?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Removes the entries with these ranks. Ranks that are already gone are ignored.
    pub fn remove(
        &self,
        id: PlaylistId,
        ranks: &[String],
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let ranks = ranks.to_vec();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("remove playlist items", move |tx| {
                if !playlist_exists(tx, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                if ranks.is_empty() {
                    return Ok(Ok(()));
                }
                {
                    let mut delete =
                        tx.prepare("DELETE FROM playlist_items WHERE playlist_id = ?1 AND rank = ?2")?;
                    for rank in &ranks {
                        delete.execute(params![id.0, rank])?;
                    }
                }
                tx.execute("UPDATE playlists SET updated_at = ?1 WHERE id = ?2", params![now, id.0])?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Moves the entry with `from` rank so that it ends up at `to`, from 0.
    pub fn move_item(
        &self,
        id: PlaylistId,
        from: &str,
        to: u32,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let from = from.to_owned();
        let to = usize::try_from(to).unwrap_or(usize::MAX);
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("move playlist item", move |tx| {
                if !playlist_exists(tx, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                let mut ranks = visible_ranks(tx, id)?;
                let Some(from_position) = ranks.iter().position(|rank| rank == &from) else {
                    return Ok(Err(not_found("playlist item")));
                };
                let count = ranks.len();
                let target = to.min(count.saturating_sub(1));
                if target == from_position {
                    return Ok(Ok(()));
                }
                let mut from_rank = from;
                let mut rank = {
                    let low = if target > 0 {
                        Some(remaining_rank(&ranks, from_position, target - 1))
                    } else {
                        None
                    };
                    let high = if target + 1 < count {
                        Some(remaining_rank(&ranks, from_position, target))
                    } else {
                        None
                    };
                    between(low, high)
                };
                if rank.is_none() {
                    rebalance(tx, id)?;
                    ranks = visible_ranks(tx, id)?;
                    from_rank = ranks[from_position].clone();
                    let low = if target > 0 {
                        Some(remaining_rank(&ranks, from_position, target - 1))
                    } else {
                        None
                    };
                    let high = if target + 1 < count {
                        Some(remaining_rank(&ranks, from_position, target))
                    } else {
                        None
                    };
                    rank = between(low, high);
                }
                let Some(rank) = rank else {
                    return Err(corrupted("could not place the moved playlist item"));
                };
                let changed = tx.execute(
                    "UPDATE playlist_items SET rank = ?1 WHERE playlist_id = ?2 AND rank = ?3",
                    params![rank, id.0, from_rank],
                )?;
                if changed == 0 {
                    return Err(corrupted("the moved playlist item disappeared"));
                }
                tx.execute("UPDATE playlists SET updated_at = ?1 WHERE id = ?2", params![now, id.0])?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Replaces every entry with these tracks, in order, with fresh ranks.
    pub fn replace_items(
        &self,
        id: PlaylistId,
        tracks: &[TrackId],
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let tracks = tracks.to_vec();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("replace playlist items", move |tx| {
                if !playlist_exists(tx, id)? {
                    return Ok(Err(not_found("playlist")));
                }
                for track in &tracks {
                    if !track_exists(tx, *track)? {
                        return Ok(Err(not_found("track")));
                    }
                }
                let ranks = spread(tracks.len()).ok_or_else(|| corrupted("could not spread playlist ranks"))?;
                tx.execute("DELETE FROM playlist_items WHERE playlist_id = ?1", [id.0])?;
                {
                    let mut insert = tx.prepare(
                        "INSERT INTO playlist_items(playlist_id, rank, track_id, added_at) VALUES (?1, ?2, ?3, ?4)",
                    )?;
                    for (rank, track) in ranks.into_iter().zip(tracks) {
                        insert.execute(params![id.0, rank, track.0, now])?;
                    }
                }
                tx.execute("UPDATE playlists SET updated_at = ?1 WHERE id = ?2", params![now, id.0])?;
                Ok(Ok(()))
            })
            .await?
        })
    }
}

fn visible_rank(conn: &Connection, id: PlaylistId, offset: usize) -> rusqlite::Result<Option<String>> {
    conn.query_row(
        "SELECT pi.rank FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = ?1 AND t.hidden = 0 ORDER BY pi.rank LIMIT 1 OFFSET ?2",
        params![id.0, i64::try_from(offset).unwrap_or(i64::MAX)],
        |row| row.get(0),
    )
    .optional()
}

fn visible_ranks(conn: &Connection, id: PlaylistId) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT pi.rank FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = ?1 AND t.hidden = 0 ORDER BY pi.rank",
    )?;
    let rows = stmt.query_map([id.0], |row| row.get(0))?;
    rows.collect()
}

fn remaining_rank(ranks: &[String], removed: usize, index: usize) -> &str {
    let source = if index < removed { index } else { index + 1 };
    &ranks[source]
}

fn rebalance(conn: &Connection, id: PlaylistId) -> rusqlite::Result<()> {
    let mut rows = Vec::new();
    {
        let mut stmt = conn.prepare("SELECT track_id, added_at FROM playlist_items WHERE playlist_id = ?1 ORDER BY rank")?;
        let mut query = stmt.query([id.0])?;
        while let Some(row) = query.next()? {
            rows.push((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?));
        }
    }
    let ranks = spread(rows.len()).ok_or_else(|| corrupted("could not spread playlist ranks"))?;
    conn.execute("DELETE FROM playlist_items WHERE playlist_id = ?1", [id.0])?;
    let mut insert = conn.prepare(
        "INSERT INTO playlist_items(playlist_id, rank, track_id, added_at) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for ((track, added_at), rank) in rows.into_iter().zip(ranks) {
        insert.execute(params![id.0, rank, track, added_at])?;
    }
    Ok(())
}
