//! Albums: list pages and details.

use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};

use au_contracts::engine::{AlbumDetail, AlbumFilter, AlbumPage, AlbumSort};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, CoverId};
use au_contracts::model::{Album, AlbumRef, ArtistRef, Track};
use rusqlite::types::Value;
use rusqlite::{Connection, params_from_iter};

use super::filter::{album_filter, album_order};
use super::renew::audio_format;
use super::tracks::load_tracks;
use super::{LibraryRepo, marks, not_found};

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

pub(super) fn load_albums(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Album>> {
    let mut loaded = HashMap::new();
    for chunk in ids.chunks(500) {
        load_album_chunk(conn, chunk, &mut loaded)?;
    }
    Ok(ids.iter().filter_map(|id| loaded.get(id).cloned()).collect())
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct VersionRank {
    missing: u8,
    missing_since: Reverse<Option<i64>>,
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
                                missing: u8::from(missing_since.is_some()),
                                missing_since: Reverse(missing_since),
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
}
