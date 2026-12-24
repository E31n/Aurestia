//! The names of albums, artists and playlists, and which songs they belong to.

use std::collections::HashMap;

use rusqlite::{Connection, params_from_iter};

use super::read::placeholders;

/// What the found songs belong to.
pub(super) struct Links {
    /// The album of every song that may be shown. Songs that are hidden or gone are missing here.
    pub(super) albums: HashMap<i64, Option<i64>>,
    /// Pairs of a song and one of its artists.
    pub(super) artists: Vec<(i64, i64)>,
}

pub(super) fn read_links(conn: &Connection, tracks: &[i64]) -> rusqlite::Result<Links> {
    let marks = placeholders(tracks.len());
    let sql = format!("SELECT id, album_id FROM tracks WHERE +hidden = 0 AND id IN ({marks})");
    let albums = conn
        .prepare(&sql)?
        .query_map(params_from_iter(tracks), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let sql = format!("SELECT track_id, artist_id FROM track_artists WHERE track_id IN ({marks})");
    let artists = conn
        .prepare(&sql)?
        .query_map(params_from_iter(tracks), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Links { albums, artists })
}

/// The id, title and artist of albums.
pub(super) fn read_album_names(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<(i64, String, String)>> {
    let sql = format!(
        "SELECT a.id, a.title, COALESCE(ar.name, '') FROM albums a LEFT JOIN artists ar ON ar.id = a.artist_id \
         WHERE a.id IN ({})",
        placeholders(ids.len())
    );
    conn.prepare(&sql)?
        .query_map(params_from_iter(ids), |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}

pub(super) fn read_artist_names(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<(i64, String)>> {
    let sql = format!("SELECT id, name FROM artists WHERE id IN ({})", placeholders(ids.len()));
    conn.prepare(&sql)?
        .query_map(params_from_iter(ids), |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// The id, name and time of the last change of every playlist.
pub(super) fn read_playlist_names(conn: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    conn.prepare("SELECT id, name, updated_at FROM playlists")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect()
}
