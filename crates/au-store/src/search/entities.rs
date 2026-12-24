//! Reading albums, artists, playlists and what links them to tracks.

use std::collections::HashMap;

use au_contracts::engine::SmartRules;
use au_contracts::ids::{AlbumId, ArtistId, CoverId, PlaylistId, SourceId, TrackId};
use au_contracts::model::{Album, AlbumRef, Artist, ArtistRef, Playlist, PlaylistKind, SyncState};
use rusqlite::{Connection, params_from_iter};

use super::read::{as_u16, as_u32, placeholders};

pub(super) fn read_relations(
    conn: &Connection,
    ids: &[TrackId],
) -> rusqlite::Result<(Vec<(i64, i64)>, Vec<(i64, i64)>)> {
    if ids.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let marks = placeholders(ids.len());
    let mut albums = Vec::new();
    {
        let sql = format!(
            "SELECT id, album_id FROM tracks WHERE hidden = 0 AND album_id IS NOT NULL AND id IN ({marks})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(ids.iter().map(|id| id.0)))?;
        while let Some(row) = rows.next()? {
            albums.push((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?));
        }
    }
    let mut artists = Vec::new();
    {
        let sql = format!(
            "SELECT track_id, artist_id FROM track_artists WHERE track_id IN ({marks}) ORDER BY track_id, position"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(ids.iter().map(|id| id.0)))?;
        while let Some(row) = rows.next()? {
            artists.push((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?));
        }
    }
    Ok((albums, artists))
}

pub(super) fn read_album_labels(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<(i64, String, String)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!(
        "SELECT a.id, a.title, COALESCE(ar.name, '') FROM albums a LEFT JOIN artists ar ON ar.id = a.artist_id \
         WHERE a.id IN ({})",
        placeholders(ids.len())
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(ids.iter().copied()), |row| {
        let id: i64 = row.get(0)?;
        let title: String = row.get(1)?;
        let artist: String = row.get(2)?;
        Ok((id, title, artist))
    })?;
    let mut out: Vec<(i64, String, String)> = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(super) fn read_artist_labels(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<(i64, String)>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!("SELECT id, name FROM artists WHERE id IN ({})", placeholders(ids.len()));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(ids.iter().copied()), |row| {
        let id: i64 = row.get(0)?;
        let name: String = row.get(1)?;
        Ok((id, name))
    })?;
    let mut out: Vec<(i64, String)> = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(super) fn read_playlist_labels(conn: &Connection) -> rusqlite::Result<Vec<(i64, String, i64)>> {
    let mut stmt = conn.prepare("SELECT id, name, updated_at FROM playlists ORDER BY id")?;
    let rows = stmt.query_map([], |row| {
        let id: i64 = row.get(0)?;
        let name: String = row.get(1)?;
        let updated_at: i64 = row.get(2)?;
        Ok((id, name, updated_at))
    })?;
    let mut out: Vec<(i64, String, i64)> = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(super) fn read_albums(conn: &Connection, ids: &[AlbumId]) -> rusqlite::Result<Vec<Album>> {
    let mut wanted: Vec<i64> = ids.iter().map(|id| id.0).collect();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let marks = placeholders(wanted.len());
    let mut labels: HashMap<i64, AlbumLabel> = HashMap::new();
    {
        let sql = format!(
            "SELECT a.id, a.title, a.artist_id, ar.name, a.year, a.cover_id, a.compilation, a.added_at \
             FROM albums a LEFT JOIN artists ar ON ar.id = a.artist_id WHERE a.id IN ({marks})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let year = row.get::<_, Option<i64>>(4)?.and_then(as_u16);
            labels.insert(
                id,
                AlbumLabel {
                    title: row.get(1)?,
                    artist_id: row.get(2)?,
                    artist_name: row.get(3)?,
                    year,
                    cover_id: row.get(5)?,
                    compilation: row.get::<_, i64>(6)? != 0,
                    added_at: row.get(7)?,
                },
            );
        }
    }
    let mut counts: HashMap<i64, (u32, u64)> = HashMap::new();
    {
        let sql = format!(
            "SELECT DISTINCT v.album_id, t.id, t.duration_ms FROM track_versions v \
             JOIN sources s ON s.id = v.source_id JOIN tracks t ON t.id = v.track_id \
             WHERE s.enabled = 1 AND t.hidden = 0 AND v.album_id IN ({marks})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let album_id: i64 = row.get(0)?;
            let duration = u64::from(as_u32(row.get::<_, i64>(2)?));
            let entry = counts.entry(album_id).or_insert((0, 0));
            entry.0 = entry.0.saturating_add(1);
            entry.1 = entry.1.saturating_add(duration);
        }
    }
    let mut out = Vec::with_capacity(ids.len());
    for album_id in ids.iter().map(|id| id.0) {
        if let Some(label) = labels.remove(&album_id) {
            let (track_count, duration_ms) = counts.remove(&album_id).unwrap_or((0, 0));
            let AlbumLabel {
                title,
                artist_id,
                artist_name,
                year,
                cover_id,
                compilation,
                added_at,
            } = label;
            let artist = match (artist_id, artist_name) {
                (Some(artist_id), Some(name)) => Some(ArtistRef {
                    id: ArtistId(artist_id),
                    name,
                }),
                _ => None,
            };
            out.push(Album {
                id: AlbumId(album_id),
                title,
                artist,
                year,
                cover: cover_id.map(CoverId),
                track_count,
                duration_ms,
                compilation,
                added_at,
            });
        }
    }
    Ok(out)
}

struct AlbumLabel {
    title: String,
    artist_id: Option<i64>,
    artist_name: Option<String>,
    year: Option<u16>,
    cover_id: Option<i64>,
    compilation: bool,
    added_at: i64,
}

pub(super) fn read_artists(conn: &Connection, ids: &[ArtistId]) -> rusqlite::Result<Vec<Artist>> {
    let mut wanted: Vec<i64> = ids.iter().map(|id| id.0).collect();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let marks = placeholders(wanted.len());
    let mut labels: HashMap<i64, ArtistLabel> = HashMap::new();
    {
        let sql = format!("SELECT id, name, cover_id FROM artists WHERE id IN ({marks})");
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            labels.insert(
                id,
                ArtistLabel {
                    name: row.get(1)?,
                    cover_id: row.get(2)?,
                },
            );
        }
    }
    let mut track_counts: HashMap<i64, u32> = HashMap::new();
    {
        let sql = format!(
            "SELECT ta.artist_id, count(*) FROM track_artists ta JOIN tracks t ON t.id = ta.track_id \
             WHERE t.hidden = 0 AND ta.artist_id IN ({marks}) GROUP BY ta.artist_id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            track_counts.insert(row.get(0)?, as_u32(row.get::<_, i64>(1)?));
        }
    }
    let mut album_counts: HashMap<i64, u32> = HashMap::new();
    {
        let sql = format!(
            "SELECT ta.artist_id, count(DISTINCT t.album_id) FROM track_artists ta \
             JOIN tracks t ON t.id = ta.track_id \
             WHERE ta.artist_id IN ({marks}) AND t.hidden = 0 AND t.album_id IS NOT NULL GROUP BY ta.artist_id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            album_counts.insert(row.get(0)?, as_u32(row.get::<_, i64>(1)?));
        }
    }
    let mut out = Vec::with_capacity(ids.len());
    for artist_id in ids.iter().map(|id| id.0) {
        if let Some(label) = labels.remove(&artist_id) {
            out.push(Artist {
                id: ArtistId(artist_id),
                name: label.name,
                album_count: album_counts.remove(&artist_id).unwrap_or(0),
                track_count: track_counts.remove(&artist_id).unwrap_or(0),
                cover: label.cover_id.map(CoverId),
            });
        }
    }
    Ok(out)
}

struct ArtistLabel {
    name: String,
    cover_id: Option<i64>,
}

pub(super) fn read_playlists(conn: &Connection, ids: &[PlaylistId]) -> rusqlite::Result<Vec<Playlist>> {
    let mut wanted: Vec<i64> = ids.iter().map(|id| id.0).collect();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let marks = placeholders(wanted.len());
    let mut rows_map: HashMap<i64, PlaylistRow> = HashMap::new();
    {
        let sql = format!(
            "SELECT p.id, p.name, p.kind, p.source_id, p.cover_id, p.sync, p.updated_at, p.rules_json \
             FROM playlists p WHERE p.id IN ({marks})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            rows_map.insert(
                id,
                PlaylistRow {
                    name: row.get(1)?,
                    kind: row.get(2)?,
                    source_id: row.get(3)?,
                    cover_id: row.get(4)?,
                    sync: row.get(5)?,
                    updated_at: row.get(6)?,
                    rules_json: row.get(7)?,
                },
            );
        }
    }
    let mut counts: HashMap<i64, (u32, u64)> = HashMap::new();
    {
        let sql = format!(
            "SELECT pi.playlist_id, count(*), COALESCE(sum(t.duration_ms), 0) FROM playlist_items pi \
             JOIN tracks t ON t.id = pi.track_id \
             WHERE t.hidden = 0 AND pi.playlist_id IN ({marks}) GROUP BY pi.playlist_id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let playlist_id: i64 = row.get(0)?;
            let count = as_u32(row.get::<_, i64>(1)?);
            let duration = u64::try_from(row.get::<_, i64>(2)?.max(0)).unwrap_or(0);
            counts.insert(playlist_id, (count, duration));
        }
    }
    let mut out = Vec::with_capacity(ids.len());
    for playlist_id in ids.iter().map(|id| id.0) {
        if let Some(row) = rows_map.remove(&playlist_id) {
            let (track_count, duration_ms) = counts.remove(&playlist_id).unwrap_or((0, 0));
            let kind = parse_playlist_kind(&row.kind);
            let rules = if matches!(kind, PlaylistKind::Smart) {
                row.rules_json
                    .as_deref()
                    .and_then(|json| serde_json::from_str::<SmartRules>(json).ok())
            } else {
                None
            };
            out.push(Playlist {
                id: PlaylistId(playlist_id),
                name: row.name,
                kind,
                track_count,
                duration_ms,
                cover: row.cover_id.map(CoverId),
                source: row.source_id.map(SourceId),
                sync: parse_sync_state(&row.sync),
                updated_at: row.updated_at,
                rules,
            });
        }
    }
    Ok(out)
}

struct PlaylistRow {
    name: String,
    kind: String,
    source_id: Option<i64>,
    cover_id: Option<i64>,
    sync: String,
    updated_at: i64,
    rules_json: Option<String>,
}

fn parse_playlist_kind(raw: &str) -> PlaylistKind {
    match raw.to_ascii_lowercase().as_str() {
        "smart" => PlaylistKind::Smart,
        "mix" => PlaylistKind::Mix,
        _ => PlaylistKind::Manual,
    }
}

fn parse_sync_state(raw: &str) -> SyncState {
    match raw.to_ascii_lowercase().as_str() {
        "synced" => SyncState::Synced,
        "pending" => SyncState::Pending,
        "conflict" => SyncState::Conflict,
        _ => SyncState::LocalOnly,
    }
}
