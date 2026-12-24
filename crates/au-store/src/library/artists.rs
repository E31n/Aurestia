//! Artists: list pages and details.

use std::collections::{HashMap, HashSet};

use au_contracts::engine::{ArtistDetail, ArtistPage};
use au_contracts::error::CoreError;
use au_contracts::ids::{ArtistId, CoverId};
use au_contracts::model::{Album, Artist};
use rusqlite::{Connection, params, params_from_iter};

use super::albums::load_albums;
use super::filter::ALBUM_VISIBLE;
use super::tracks::load_tracks;
use super::{LibraryRepo, marks, not_found};

pub(super) const ARTIST_VISIBLE: &str = "(EXISTS(SELECT 1 FROM track_artists ta \
    JOIN tracks t ON t.id = ta.track_id AND +t.hidden = 0 WHERE ta.artist_id = a.id) \
    OR EXISTS(SELECT 1 FROM albums al \
    JOIN track_versions v ON v.album_id = al.id JOIN sources s ON s.id = v.source_id AND s.enabled \
    JOIN tracks t ON t.id = v.track_id AND +t.hidden = 0 WHERE al.artist_id = a.id))";

/// The albums that show a song by the artist `?1`.
const ALBUMS_WITH_SONGS_BY: &str = "SELECT v.album_id FROM track_artists ta \
    JOIN track_versions v ON v.track_id = ta.track_id JOIN sources s ON s.id = v.source_id AND s.enabled \
    JOIN tracks t ON t.id = v.track_id AND +t.hidden = 0 WHERE ta.artist_id = ?1";

/// What the songs of one artist say about them.
#[derive(Default)]
struct Heard {
    tracks: HashSet<i64>,
    albums: HashSet<i64>,
    /// The cover of the song they come first in, and which song that is.
    cover: Option<((i64, i64), i64)>,
}

/// Loads artists in the order of `ids`; ids that are gone are left out.
pub(crate) fn load_artists(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Artist>> {
    let mut out: HashMap<i64, Artist> = HashMap::new();
    for chunk in ids.chunks(500) {
        let marks = marks(chunk.len());
        let mut heard: HashMap<i64, Heard> = HashMap::new();
        {
            // One pass over the songs answers everything. An artist can have thousands.
            let sql = format!(
                "SELECT ta.artist_id, ta.track_id, ta.position, t.cover_id, v.album_id FROM track_artists ta \
                 JOIN tracks t ON t.id = ta.track_id AND +t.hidden = 0 \
                 LEFT JOIN track_versions v ON v.track_id = t.id \
                   AND EXISTS(SELECT 1 FROM sources s WHERE s.id = v.source_id AND s.enabled) \
                 WHERE ta.artist_id IN ({marks})"
            );
            let mut stmt = conn.prepare_cached(&sql)?;
            let mut rows = stmt.query(params_from_iter(chunk))?;
            while let Some(row) = rows.next()? {
                let heard = heard.entry(row.get(0)?).or_default();
                let track: i64 = row.get(1)?;
                heard.tracks.insert(track);
                if let Some(cover) = row.get::<_, Option<i64>>(3)? {
                    let place = (row.get::<_, i64>(2)?, track);
                    if heard.cover.is_none_or(|(first, _)| place < first) {
                        heard.cover = Some((place, cover));
                    }
                }
                heard.albums.extend(row.get::<_, Option<i64>>(4)?);
            }
        }
        {
            let sql =
                format!("SELECT a.artist_id, a.id FROM albums a WHERE a.artist_id IN ({marks}) AND {ALBUM_VISIBLE}");
            let mut stmt = conn.prepare_cached(&sql)?;
            let mut rows = stmt.query(params_from_iter(chunk))?;
            while let Some(row) = rows.next()? {
                heard.entry(row.get(0)?).or_default().albums.insert(row.get(1)?);
            }
        }
        let sql = format!("SELECT id, name, cover_id FROM artists WHERE id IN ({marks})");
        let mut stmt = conn.prepare_cached(&sql)?;
        let mut rows = stmt.query(params_from_iter(chunk))?;
        while let Some(row) = rows.next()? {
            let id: i64 = row.get(0)?;
            let heard = heard.remove(&id).unwrap_or_default();
            let own_cover: Option<i64> = row.get(2)?;
            let artist = Artist {
                id: ArtistId(id),
                name: row.get(1)?,
                album_count: u32::try_from(heard.albums.len()).unwrap_or(u32::MAX),
                track_count: u32::try_from(heard.tracks.len()).unwrap_or(u32::MAX),
                cover: own_cover.or(heard.cover.map(|(_, cover)| cover)).map(CoverId),
            };
            out.insert(id, artist);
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
    pub fn artists(&self, offset: u32, limit: u32) -> au_contracts::rt::BoxFut<'static, Result<ArtistPage, CoreError>> {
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

    pub fn artist(&self, id: ArtistId) -> au_contracts::rt::BoxFut<'static, Result<ArtistDetail, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| -> rusqlite::Result<Result<ArtistDetail, CoreError>> {
                    let artist = load_artists(conn, &[id.0])?.into_iter().next();
                    let Some(artist) = artist else {
                        return Ok(Err(not_found("artist")));
                    };
                    let album_ids: Vec<i64> = {
                        let sql = format!(
                            "SELECT a.id FROM albums a WHERE {ALBUM_VISIBLE} \
                             AND (a.artist_id = ?1 OR (a.artist_id IS NULL AND a.id IN ({ALBUMS_WITH_SONGS_BY})))"
                        );
                        let mut stmt = conn.prepare_cached(&sql)?;
                        stmt.query_map([id.0], |row| row.get(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    let mut albums = load_albums(conn, &album_ids)?;
                    sort_by_year(&mut albums);
                    let appears_ids: Vec<i64> = {
                        let sql = format!(
                            "SELECT a.id FROM albums a WHERE a.artist_id <> ?1 AND a.id IN ({ALBUMS_WITH_SONGS_BY})"
                        );
                        let mut stmt = conn.prepare_cached(&sql)?;
                        stmt.query_map([id.0], |row| row.get(0))?
                            .collect::<rusqlite::Result<Vec<_>>>()?
                    };
                    let mut appears_on = load_albums(conn, &appears_ids)?;
                    sort_by_year(&mut appears_on);
                    let top_ids: Vec<i64> = {
                        let mut stmt = conn.prepare_cached(
                            "SELECT t.id FROM tracks t WHERE +t.hidden = 0 AND t.id IN (\
                               SELECT track_id FROM track_artists WHERE artist_id = ?1 \
                               UNION SELECT id FROM tracks WHERE album_id IN (SELECT id FROM albums WHERE artist_id = ?1)) \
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
