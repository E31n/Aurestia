//! Albums and artists: list pages and details.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use au_contracts::engine::{AlbumDetail, AlbumFilter, AlbumPage, AlbumSort, ArtistDetail, ArtistPage};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, CoverId};
use au_contracts::model::{Album, AlbumRef, Artist, ArtistRef, Track};
use rusqlite::types::Value;
use rusqlite::{Connection, params, params_from_iter};

use super::filter::{album_filter, album_order};
use super::renew::audio_format;
use super::tracks::load_tracks;
use super::{LibraryRepo, marks, not_found};

pub(super) const ARTIST_VISIBLE: &str = "(EXISTS(SELECT 1 FROM track_artists ta \
    JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 WHERE ta.artist_id = a.id) \
    OR EXISTS(SELECT 1 FROM albums al \
    JOIN track_versions v ON v.album_id = al.id JOIN sources s ON s.id = v.source_id AND s.enabled \
    JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE al.artist_id = a.id))";

fn load_album_chunk(
    conn: &Connection,
    chunk: &[i64],
    out: &mut HashMap<i64, Album>,
) -> rusqlite::Result<()> {
    let marks = marks(chunk.len());
    let values: Vec<Value> = chunk.iter().map(|id| Value::Integer(*id)).collect();
    {
        let sql = format!(
            "SELECT a.id, a.title, a.artist_id, ar.name, a.compilation, a.added_at, a.year, a.cover_id \
             FROM albums a LEFT JOIN artists ar ON ar.id = a.artist_id WHERE a.id IN ({marks})"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            let artist_id: Option<i64> = row.get(2)?;
            let artist_name: Option<String> = row.get(3)?;
            let artist = match (artist_id, artist_name) {
                (Some(id), Some(name)) => Some(ArtistRef {
                    id: ArtistId(id),
                    name,
                }),
                _ => None,
            };
            let year: Option<i64> = row.get(6)?;
            let cover: Option<i64> = row.get(7)?;
            Ok((
                row.get::<_, i64>(0)?,
                Album {
                    id: AlbumId(row.get(0)?),
                    title: row.get(1)?,
                    artist,
                    year: year.and_then(|value| u16::try_from(value).ok()),
                    cover: cover.map(CoverId),
                    track_count: 0,
                    duration_ms: 0,
                    compilation: row.get::<_, bool>(4)?,
                    added_at: row.get(5)?,
                },
            ))
        })?;
        for row in rows {
            let (id, album) = row?;
            out.insert(id, album);
        }
    }
    let mut firsts: HashMap<i64, (Option<i64>, Option<i64>)> = HashMap::new();
    let mut seen: HashMap<i64, BTreeSet<i64>> = HashMap::new();
    let mut durations: HashMap<i64, u64> = HashMap::new();
    {
        let sql = format!(
            "SELECT v.album_id, t.id, t.year, t.cover_id, t.duration_ms \
             FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled = 1 \
             JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 \
             WHERE v.album_id IN ({marks}) \
             ORDER BY v.album_id, (v.missing_since IS NOT NULL), ifnull(v.disc_no, 1), \
               (v.track_no IS NULL), v.track_no, t.id, v.id"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })?;
        for row in rows {
            let (album_id, track_id, year, cover, duration) = row?;
            firsts.entry(album_id).or_insert((year, cover));
            if seen.entry(album_id).or_default().insert(track_id) {
                let add = u64::try_from(duration).unwrap_or(0);
                *durations.entry(album_id).or_insert(0) += add;
            }
        }
    }
    for (id, album) in out.iter_mut() {
        if let Some((year, cover)) = firsts.get(id) {
            album.year = year.and_then(|value| u16::try_from(value).ok());
            album.cover = cover.map(CoverId);
        }
        if let Some(tracks) = seen.get(id) {
            album.track_count = u32::try_from(tracks.len()).unwrap_or(u32::MAX);
        }
        if let Some(duration) = durations.get(id) {
            album.duration_ms = *duration;
        }
    }
    Ok(())
}

fn load_albums(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Album>> {
    let mut loaded = HashMap::new();
    for chunk in ids.chunks(500) {
        load_album_chunk(conn, chunk, &mut loaded)?;
    }
    Ok(ids.iter().filter_map(|id| loaded.get(id).cloned()).collect())
}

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

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct VersionRank {
    class: u8,
    rank: Reverse<u32>,
    priority: Reverse<i64>,
    id: i64,
}

struct ChosenVersion {
    rank: VersionRank,
    disc_no: Option<i64>,
    track_no: Option<i64>,
    sort_title: String,
}

struct AlbumEntry {
    track_id: i64,
    disc_no: Option<i64>,
    track_no: Option<i64>,
    sort_title: String,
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
    pub fn albums(
        &self,
        filter: AlbumFilter,
        sort: AlbumSort,
        offset: u32,
        limit: u32,
    ) -> au_contracts::rt::BoxFut<'static, Result<AlbumPage, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let filter = album_filter(&filter)?;
            let order = album_order(sort);
            db.read(move |conn| {
                let count_sql = format!("SELECT count(*) FROM albums a WHERE {}", filter.clause);
                let total: i64 = conn.prepare_cached(&count_sql)?.query_row(
                    params_from_iter(filter.params.iter()),
                    |row| row.get(0),
                )?;
                let limit = limit.min(500);
                let page_sql = format!(
                    "SELECT a.id FROM albums a WHERE {} ORDER BY {order} LIMIT ? OFFSET ?",
                    filter.clause
                );
                let mut page_params = filter.params.clone();
                page_params.push(Value::Integer(i64::from(limit)));
                page_params.push(Value::Integer(i64::from(offset)));
                let ids: Vec<i64> = {
                    let mut stmt = conn.prepare_cached(&page_sql)?;
                    stmt.query_map(params_from_iter(page_params.iter()), |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                };
                let items = load_albums(conn, &ids)?;
                Ok(AlbumPage {
                    items,
                    total: u32::try_from(total).unwrap_or(u32::MAX),
                    offset,
                })
            })
            .await
        })
    }

    pub fn album(
        &self,
        id: AlbumId,
    ) -> au_contracts::rt::BoxFut<'static, Result<AlbumDetail, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| -> rusqlite::Result<Result<AlbumDetail, CoreError>> {
                    let album = load_albums(conn, &[id.0])?.into_iter().next();
                    let Some(album) = album else {
                        return Ok(Err(not_found("album")));
                    };
                    let mut best: HashMap<i64, ChosenVersion> = HashMap::new();
                    {
                        let mut stmt = conn.prepare_cached(
                            "SELECT v.track_id, t.sort_title, v.disc_no, v.track_no, v.missing_since, s.kind, \
                             s.priority, v.codec, v.sample_rate_hz, v.bit_depth, v.channels, v.bitrate_kbps, v.id, \
                             EXISTS(SELECT 1 FROM downloads d WHERE d.version_id = v.id AND d.state = 'done') \
                             FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled = 1 \
                             JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = ?1",
                        )?;
                        let rows = stmt.query_map([id.0], |row| {
                            Ok((
                                row.get::<_, i64>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, Option<i64>>(2)?,
                                row.get::<_, Option<i64>>(3)?,
                                row.get::<_, Option<i64>>(4)?,
                                row.get::<_, String>(5)?,
                                row.get::<_, i64>(6)?,
                                row.get::<_, String>(7)?,
                                row.get::<_, Option<i64>>(8)?,
                                row.get::<_, Option<i64>>(9)?,
                                row.get::<_, Option<i64>>(10)?,
                                row.get::<_, Option<i64>>(11)?,
                                row.get::<_, i64>(12)?,
                                row.get::<_, bool>(13)?,
                            ))
                        })?;
                        for row in rows {
                            let (
                                track_id,
                                sort_title,
                                disc_no,
                                track_no,
                                missing_since,
                                kind,
                                priority,
                                codec,
                                sample,
                                depth,
                                channels,
                                bitrate,
                                version_id,
                                downloaded,
                            ) = row?;
                            let format = audio_format(&codec, sample, depth, channels, bitrate);
                            let class = if missing_since.is_some() {
                                2
                            } else if kind == "local" || downloaded {
                                0
                            } else {
                                1
                            };
                            let rank = VersionRank {
                                class,
                                rank: Reverse(format.rank()),
                                priority: Reverse(priority),
                                id: version_id,
                            };
                            let replace = best.get(&track_id).is_none_or(|old| rank < old.rank);
                            if replace {
                                best.insert(
                                    track_id,
                                    ChosenVersion {
                                        rank,
                                        disc_no,
                                        track_no,
                                        sort_title,
                                    },
                                );
                            }
                        }
                    }
                    let mut entries: Vec<AlbumEntry> = best
                        .into_iter()
                        .map(|(track_id, chosen)| AlbumEntry {
                            track_id,
                            disc_no: chosen.disc_no,
                            track_no: chosen.track_no,
                            sort_title: chosen.sort_title,
                        })
                        .collect();
                    entries.sort_by(|a, b| {
                        (
                            a.disc_no.unwrap_or(1),
                            a.track_no.is_none(),
                            a.track_no.unwrap_or(0),
                            &a.sort_title,
                            a.track_id,
                        )
                            .cmp(&(
                                b.disc_no.unwrap_or(1),
                                b.track_no.is_none(),
                                b.track_no.unwrap_or(0),
                                &b.sort_title,
                                b.track_id,
                            ))
                    });
                    let track_ids: Vec<i64> = entries.iter().map(|entry| entry.track_id).collect();
                    let tracks = load_tracks(conn, &track_ids)?;
                    let album_ref = AlbumRef {
                        id: album.id,
                        title: album.title.clone(),
                    };
                    let mut groups: Vec<(i64, Vec<Track>)> = Vec::new();
                    for (entry, mut track) in entries.into_iter().zip(tracks.into_iter()) {
                        track.album = Some(album_ref.clone());
                        track.disc_no = entry.disc_no.and_then(|value| u16::try_from(value).ok());
                        track.track_no = entry.track_no.and_then(|value| u16::try_from(value).ok());
                        let disc = entry.disc_no.unwrap_or(1);
                        if let Some((last_disc, list)) = groups.last_mut()
                            && *last_disc == disc
                        {
                            list.push(track);
                            continue;
                        }
                        groups.push((disc, vec![track]));
                    }
                    let discs = groups.into_iter().map(|(_, tracks)| tracks).collect();
                    Ok(Ok(AlbumDetail { album, discs }))
                })
                .await?
        })
    }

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
                    let album_ids: Vec<i64> = conn
                        .prepare_cached(
                            "SELECT DISTINCT a.id FROM albums a \
                             WHERE EXISTS(SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled \
                               JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = a.id) \
                             AND (a.artist_id = ?1 OR (a.artist_id IS NULL AND EXISTS(\
                               SELECT 1 FROM track_artists ta JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                               JOIN track_versions v ON v.track_id = t.id \
                               JOIN sources s ON s.id = v.source_id AND s.enabled \
                               WHERE ta.artist_id = ?1 AND v.album_id = a.id)))",
                        )?
                        .query_map([id.0], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    let mut albums = load_albums(conn, &album_ids)?;
                    sort_by_year(&mut albums);
                    let appears_ids: Vec<i64> = conn
                        .prepare_cached(
                            "SELECT DISTINCT a.id FROM albums a \
                             WHERE EXISTS(SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled \
                               JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = a.id) \
                             AND a.artist_id IS NOT NULL AND a.artist_id <> ?1 \
                             AND EXISTS(SELECT 1 FROM track_artists ta JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
                               JOIN track_versions v ON v.track_id = t.id \
                               JOIN sources s ON s.id = v.source_id AND s.enabled \
                               WHERE ta.artist_id = ?1 AND v.album_id = a.id)",
                        )?
                        .query_map([id.0], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    let mut appears_on = load_albums(conn, &appears_ids)?;
                    sort_by_year(&mut appears_on);
                    let top_ids: Vec<i64> = conn
                        .prepare_cached(
                            "SELECT t.id FROM tracks t WHERE t.hidden = 0 AND (\
                               EXISTS(SELECT 1 FROM track_artists ta WHERE ta.track_id = t.id AND ta.artist_id = ?1) \
                               OR EXISTS(SELECT 1 FROM albums al WHERE al.id = t.album_id AND al.artist_id = ?1)) \
                             ORDER BY t.play_count DESC, ifnull(t.rating, 0) DESC, t.sort_title ASC, t.id ASC LIMIT 10",
                        )?
                        .query_map([id.0], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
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
