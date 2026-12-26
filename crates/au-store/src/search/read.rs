//! Asking the search tables for candidates.

use au_contracts::ids::TrackId;
use rusqlite::{Connection, params};

pub(super) fn placeholders(count: usize) -> String {
    vec!["?"; count].join(",")
}

pub(super) fn as_u32(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

pub(super) fn fts_track_ids(
    conn: &Connection,
    expression: &str,
    limit: i64,
    cold: bool,
) -> rusqlite::Result<Vec<TrackId>> {
    let sql = if cold {
        "SELECT tracks_fts.rowid FROM tracks_fts JOIN tracks t ON t.id = tracks_fts.rowid \
         WHERE tracks_fts MATCH ?1 AND +t.hidden = 0 ORDER BY tracks_fts.rank LIMIT ?2"
    } else {
        "SELECT tracks_fts.rowid FROM tracks_fts JOIN tracks t ON t.id = tracks_fts.rowid \
         WHERE tracks_fts MATCH ?1 AND +t.hidden = 0 LIMIT ?2"
    };
    conn.prepare_cached(sql)?
        .query_map(params![expression, limit], |row| Ok(TrackId(row.get(0)?)))?
        .collect()
}

pub(super) fn fts_lyric_ids(conn: &Connection, expression: &str, limit: i64) -> rusqlite::Result<Vec<TrackId>> {
    conn.prepare_cached(
        "SELECT lyrics_fts.rowid FROM lyrics_fts JOIN tracks t ON t.id = lyrics_fts.rowid \
         WHERE lyrics_fts MATCH ?1 AND +t.hidden = 0 LIMIT ?2",
    )?
    .query_map(params![expression, limit], |row| Ok(TrackId(row.get(0)?)))?
    .collect()
}
