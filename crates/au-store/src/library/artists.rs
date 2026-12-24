//! Artists: list pages and details.

use std::collections::HashMap;

use au_contracts::engine::{ArtistDetail, ArtistPage};
use au_contracts::error::CoreError;
use au_contracts::ids::{ArtistId, CoverId};
use au_contracts::model::{Album, Artist};
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};

use super::albums::load_albums;
use super::tracks::load_tracks;
use super::{LibraryRepo, marks, not_found};

pub(super) const ARTIST_VISIBLE: &str = "(EXISTS(SELECT 1 FROM track_artists ta \
    JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 WHERE ta.artist_id = a.id) \
    OR EXISTS(SELECT 1 FROM albums al \
    JOIN track_versions v ON v.album_id = al.id JOIN sources s ON s.id = v.source_id AND s.enabled \
    JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE al.artist_id = a.id))";

fn load_artists(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Artist>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut out: HashMap<i64, Artist> = HashMap::new();
    let mut track_counts: HashMap<i64, i64> = HashMap::new();
    let mut album_counts: HashMap<i64, i64> = HashMap::new();
    let mut covers: HashMap<i64, i64> = HashMap::new();
    for chunk in ids.chunks(500) {
        let marks = marks(chunk.len());
        let values: Vec<Value> = chunk.iter().map(|id| Value::Integer(*id)).collect();
        {
            let sql = format!("SELECT a.id, a.name, a.cover_id FROM artists a WHERE a.id IN ({marks})");
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
                let cover: Option<i64> = row.get(2)?;
                Ok((
                    row.get::<_, i64>(0)?,
                    Artist {
                        id: ArtistId(row.get(0)?),
                        name: row.get(1)?,
                        album_count: 0,
                        track_count: 0,
                        cover: cover.map(CoverId),
                    },
                ))
            })?;
            for row in rows {
                let (id, artist) = row?;
                out.insert(id, artist);
            }
        }
        {
            let sql = format!(
                "SELECT ta.artist_id, count(DISTINCT ta.track_id) FROM track_artists ta \
                 JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                 WHERE ta.artist_id IN ({marks}) GROUP BY ta.artist_id"
            );
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (artist_id, count) = row?;
                track_counts.insert(artist_id, count);
            }
        }
        {
            let sql = format!(
                "SELECT artist_id, count(DISTINCT album_id) FROM (\
                   SELECT a.artist_id AS artist_id, a.id AS album_id FROM albums a \
                   WHERE a.artist_id IN ({marks}) AND EXISTS(\
                     SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled \
                     JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = a.id) \
                   UNION \
                   SELECT ta.artist_id AS artist_id, v.album_id AS album_id \
                   FROM track_artists ta JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                   JOIN track_versions v ON v.track_id = t.id \
                   JOIN sources s ON s.id = v.source_id AND s.enabled \
                   WHERE ta.artist_id IN ({marks}) AND v.album_id IS NOT NULL\
                 ) GROUP BY artist_id"
            );
            let mut params_vec = values.clone();
            params_vec.extend(values.iter().cloned());
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(params_vec.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (artist_id, count) = row?;
                album_counts.insert(artist_id, count);
            }
        }
        {
            let sql = format!(
                "SELECT ta.artist_id, t.cover_id FROM track_artists ta \
                 JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                 WHERE ta.artist_id IN ({marks}) AND t.cover_id IS NOT NULL \
                 ORDER BY ta.artist_id, ta.position, t.id"
            );
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (artist_id, cover) = row?;
                covers.entry(artist_id).or_insert(cover);
            }
        }
    }
    for (id, artist) in out.iter_mut() {
        let key = *id;
        artist.track_count = track_counts
            .get(&key)
            .and_then(|value| u32::try_from(*value).ok())
            .unwrap_or(0);
        artist.album_count = album_counts
            .get(&key)
            .and_then(|value| u32::try_from(*value).ok())
            .unwrap_or(0);
        if artist.cover.is_none() {
            artist.cover = covers.get(&key).copied().map(CoverId);
        }
    }
    Ok(ids.iter().filter_map(|id| out.get(id).cloned()).collect())
}

fn sort_by_year(albums: &mut [Album]) {
    albums.sort_by(|a, b| {
        (a.year.is_none(), a.year.unwrap_or(0), &a.title, a.id.0).cmp(&(
            b.year.is_none(),
            b.year.unwrap_or(0),
            &b.title,
            b.id.0,
        ))
    });
}

impl LibraryRepo {
    pub fn artists(
        &self,
        offset: u32,
        limit: u32,
    ) -> au_contracts::rt::BoxFut<'static, Result<ArtistPage, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let count_sql = format!("SELECT count(*) FROM artists a WHERE {ARTIST_VISIBLE}");
                let total: i64 = conn.prepare_cached(&count_sql)?.query_row([], |row| row.get(0))?;
                let limit = limit.min(500);
                let page_sql = format!(
                    "SELECT a.id FROM artists a WHERE {ARTIST_VISIBLE} ORDER BY a.sort_name ASC, a.id ASC \
                     LIMIT ?1 OFFSET ?2"
                );
                let ids: Vec<i64> = {
                    let mut stmt = conn.prepare_cached(&page_sql)?;
                    stmt.query_map(params![i64::from(limit), i64::from(offset)], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                let items = load_artists(conn, &ids)?;
                Ok(ArtistPage {
                    items,
                    total: u32::try_from(total).unwrap_or(u32::MAX),
                    offset,
                })
            })
            .await
        })
    }

    pub fn artist(
        &self,
        id: ArtistId,
    ) -> au_contracts::rt::BoxFut<'static, Result<ArtistDetail, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| -> rusqlite::Result<Result<ArtistDetail, CoreError>> {
                    let artist = load_artists(conn, &[id.0])?.into_iter().next();
                    let Some(artist) = artist else {
                        return Ok(Err(not_found("artist")));
                    };
                    let album_ids: Vec<i64> = {
                        let mut stmt = conn.prepare_cached(
                            "SELECT DISTINCT a.id FROM albums a \
                             WHERE EXISTS(SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled \
                               JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = a.id) \
                             AND (a.artist_id = ?1 OR (a.artist_id IS NULL AND EXISTS(\
                               SELECT 1 FROM track_artists ta JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                               JOIN track_versions v ON v.track_id = t.id \
                               JOIN sources s ON s.id = v.source_id AND s.enabled \
                               WHERE ta.artist_id = ?1 AND v.album_id = a.id)))",
                        )?;
                        stmt.query_map([id.0], |row| row.get(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    let mut albums = load_albums(conn, &album_ids)?;
                    sort_by_year(&mut albums);
                    let appears_ids: Vec<i64> = {
                        let mut stmt = conn.prepare_cached(
                            "SELECT DISTINCT a.id FROM albums a \
                             WHERE EXISTS(SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled \
                               JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = a.id) \
                             AND a.artist_id IS NOT NULL AND a.artist_id <> ?1 \
                             AND EXISTS(SELECT 1 FROM track_artists ta JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                               JOIN track_versions v ON v.track_id = t.id \
                               JOIN sources s ON s.id = v.source_id AND s.enabled \
                               WHERE ta.artist_id = ?1 AND v.album_id = a.id)",
                        )?;
                        stmt.query_map([id.0], |row| row.get(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    let mut appears_on = load_albums(conn, &appears_ids)?;
                    sort_by_year(&mut appears_on);
                    let top_ids: Vec<i64> = {
                        let mut stmt = conn.prepare_cached(
                            "SELECT t.id FROM tracks t WHERE t.hidden = 0 AND (\
                               EXISTS(SELECT 1 FROM track_artists ta WHERE ta.track_id = t.id AND ta.artist_id = ?1) \
                               OR EXISTS(SELECT 1 FROM albums al WHERE al.id = t.album_id AND al.artist_id = ?1)) \
                             ORDER BY t.play_count DESC, ifnull(t.rating, 0) DESC, t.sort_title ASC, t.id ASC LIMIT 10",
                        )?;
                        stmt.query_map([id.0], |row| row.get(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    let top = load_tracks(conn, &top_ids)?;
                    Ok(Ok(ArtistDetail {
                        artist,
                        albums,
                        appears_on,
                        top,
                    }))
                })
                .await?
        })
    }
}
