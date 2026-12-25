//! Plays and their history.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::{StateRepo, counts_as_play, counts_as_skip};

/// One row of the play history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryItem {
    pub id: i64,
    pub track: TrackId,
    pub source: Option<SourceId>,
    pub started_at: UnixMs,
    pub played_ms: u32,
    pub completed: bool,
    pub device: String,
}

/// A page of the play history, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryPage {
    pub items: Vec<HistoryItem>,
    pub total: u32,
    pub offset: u32,
}

/// What a finished play is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayRecord {
    pub track: TrackId,
    pub source: Option<SourceId>,
    pub started_at: UnixMs,
    pub played_ms: u32,
    pub completed: bool,
    pub device: String,
}

impl StateRepo {
    /// Stores one finished play, adding to the play or skip count when it reaches their thresholds.
    pub fn record_play(&self, play: PlayRecord) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db
                .write("state.record_play", move |tx| {
                    let duration: Option<u32> = tx
                        .query_row(
                            "SELECT duration_ms FROM tracks WHERE id = ?1",
                            [play.track.0],
                            |row| row.get(0),
                        )
                        .optional()?;
                    let Some(duration_ms) = duration else {
                        let id = play.track.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("track {id} does not exist"),
                        )));
                    };
                    let play_inc = if counts_as_play(duration_ms, play.played_ms) { 1 } else { 0 };
                    let skip_inc = if counts_as_skip(play.played_ms, play.completed) { 1 } else { 0 };
                    tx.execute(
                        "INSERT INTO plays(track_id, source_id, started_at, played_ms, completed, device) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            play.track.0,
                            play.source.map(|source| source.0),
                            play.started_at,
                            play.played_ms,
                            play.completed,
                            play.device
                        ],
                    )?;
                    tx.execute(
                        "INSERT INTO track_state(track_id) VALUES (?1) ON CONFLICT(track_id) DO NOTHING",
                        [play.track.0],
                    )?;
                    tx.execute(
                        "UPDATE track_state SET play_count = play_count + ?2, skip_count = skip_count + ?3, \
                         last_played_at = CASE WHEN last_played_at IS NULL OR last_played_at < ?4 THEN ?4 ELSE last_played_at END \
                         WHERE track_id = ?1",
                        params![play.track.0, play_inc, skip_inc, play.started_at],
                    )?;
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// One page of plays, newest first. Songs that are hidden with their source are left out until it is back.
    pub fn history(&self, offset: u32, limit: u32) -> BoxFut<'static, Result<HistoryPage, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let total: u32 = conn.query_row(
                    "SELECT count(*) FROM plays WHERE track_id NOT IN (SELECT id FROM tracks WHERE hidden)",
                    [],
                    |row| row.get(0),
                )?;
                let mut stmt = conn.prepare(
                    "SELECT id, track_id, source_id, started_at, played_ms, completed, device FROM plays \
                         WHERE track_id NOT IN (SELECT id FROM tracks WHERE hidden) \
                         ORDER BY started_at DESC, id DESC LIMIT ?1 OFFSET ?2",
                )?;
                let rows = stmt.query_map(params![i64::from(limit), i64::from(offset)], |row| {
                    Ok(HistoryItem {
                        id: row.get(0)?,
                        track: TrackId(row.get(1)?),
                        source: row.get::<_, Option<i64>>(2)?.map(SourceId),
                        started_at: row.get(3)?,
                        played_ms: row.get(4)?,
                        completed: row.get::<_, i64>(5)? != 0,
                        device: row.get(6)?,
                    })
                })?;
                let mut items = Vec::new();
                for row in rows {
                    items.push(row?);
                }
                Ok(HistoryPage { items, total, offset })
            })
            .await
        })
    }
}
