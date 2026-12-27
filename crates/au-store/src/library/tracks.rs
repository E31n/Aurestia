//! Reading songs: one, many by id, and paged lists.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap};

use au_contracts::engine::{TrackFilter, TrackPage, TrackSort};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, CoverId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    AlbumRef, ArtistRef, Availability, MusicalKey, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params_from_iter};

use super::artists::ARTIST_VISIBLE;
use super::filter::{ALBUM_VISIBLE, track_filter, track_order};
use super::renew::audio_format;
use super::{LibraryCounts, LibraryRepo, marks, not_found};

struct LoadedVersion {
    version: TrackVersion,
    duration_ms: u32,
    disc_no: Option<u16>,
    track_no: Option<u16>,
    missing: u8,
    missing_since: Option<i64>,
    class: u8,
    rank: u32,
    priority: i64,
    id: i64,
}

fn load_chunk(conn: &Connection, chunk: &[i64], out: &mut HashMap<i64, Track>) -> rusqlite::Result<()> {
    let marks = marks(chunk.len());
    let values: Vec<Value> = chunk.iter().map(|id| Value::Integer(*id)).collect();
    let base_sql = format!(
        "SELECT t.id, t.title, t.album_id, al.title, t.year, t.cover_id, t.duration_ms, \
         t.liked, t.rating, t.play_count, t.skip_count, t.last_played_at, t.added_at, \
         an.bpm, an.key_pitch, an.key_minor, t.trim_start_ms, t.trim_end_ms \
         FROM tracks t LEFT JOIN albums al ON al.id = t.album_id \
         LEFT JOIN analysis an ON an.track_id = t.id WHERE t.id IN ({marks})"
    );
    {
        let mut stmt = conn.prepare_cached(&base_sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            let album_id: Option<i64> = row.get(2)?;
            let album_title: Option<String> = row.get(3)?;
            let album = match (album_id, album_title) {
                (Some(id), Some(title)) => Some(AlbumRef { id: AlbumId(id), title }),
                _ => None,
            };
            let year: Option<i64> = row.get(4)?;
            let cover: Option<i64> = row.get(5)?;
            let duration_ms: i64 = row.get(6)?;
            let liked: i64 = row.get(7)?;
            let rating: Option<i64> = row.get(8)?;
            let play_count: i64 = row.get(9)?;
            let skip_count: i64 = row.get(10)?;
            let last_played_at: Option<i64> = row.get(11)?;
            let added_at: i64 = row.get(12)?;
            let bpm: Option<f64> = row.get(13)?;
            let key_pitch: Option<i64> = row.get(14)?;
            let key_minor: Option<i64> = row.get(15)?;
            let trim_start: i64 = row.get(16)?;
            let trim_end: Option<i64> = row.get(17)?;
            let key = key_pitch
                .and_then(|value| u8::try_from(value).ok())
                .map(|pitch_class| MusicalKey {
                    pitch_class,
                    minor: key_minor.unwrap_or(0) != 0,
                });
            let id = row.get::<_, i64>(0)?;
            Ok(Track {
                id: TrackId(id),
                title: row.get(1)?,
                artists: Vec::new(),
                album,
                disc_no: None,
                track_no: None,
                year: year.and_then(|value| u16::try_from(value).ok()),
                genres: Vec::new(),
                duration_ms: u32::try_from(duration_ms).unwrap_or(0),
                cover: cover.map(CoverId),
                versions: Vec::new(),
                state: TrackState {
                    liked: liked != 0,
                    rating: rating.and_then(|value| u8::try_from(value).ok()),
                    play_count: u32::try_from(play_count).unwrap_or(0),
                    skip_count: u32::try_from(skip_count).unwrap_or(0),
                    last_played_at,
                    added_at,
                },
                trim: Trim {
                    start_ms: u32::try_from(trim_start).unwrap_or(0),
                    end_ms: trim_end.and_then(|value| u32::try_from(value).ok()),
                },
                bpm: bpm.map(|value| value as f32),
                key,
            })
        })?;
        for row in rows {
            let track = row?;
            out.insert(track.id.0, track);
        }
    }
    let mut artists: BTreeMap<i64, Vec<ArtistRef>> = BTreeMap::new();
    {
        let sql = format!(
            "SELECT ta.track_id, a.id, a.name FROM track_artists ta JOIN artists a ON a.id = ta.artist_id \
             WHERE ta.track_id IN ({marks}) ORDER BY ta.track_id, ta.position"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                ArtistRef {
                    id: au_contracts::ids::ArtistId(row.get(1)?),
                    name: row.get(2)?,
                },
            ))
        })?;
        for row in rows {
            let (track, artist) = row?;
            artists.entry(track).or_default().push(artist);
        }
    }
    let mut genres: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    {
        let sql = format!(
            "SELECT tg.track_id, g.name FROM track_genres tg JOIN genres g ON g.id = tg.genre_id \
             WHERE tg.track_id IN ({marks}) ORDER BY tg.track_id, g.id"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (track, genre) = row?;
            genres.entry(track).or_default().push(genre);
        }
    }
    let mut versions: BTreeMap<i64, Vec<LoadedVersion>> = BTreeMap::new();
    {
        let sql = format!(
            "SELECT v.id, v.track_id, v.source_id, v.item, v.title, v.album_id, al.title, v.disc_no, v.track_no, \
             v.codec, v.sample_rate_hz, v.bit_depth, v.channels, v.bitrate_kbps, v.size_bytes, v.missing_since, \
             s.kind, s.priority, EXISTS(SELECT 1 FROM downloads d WHERE d.version_id = v.id AND d.state = 'done'), \
             an.loudness_lufs, v.rg_track_db, v.rg_track_peak, v.rg_album_db, v.rg_album_peak, v.duration_ms \
             FROM track_versions v JOIN sources s ON s.id = v.source_id AND s.enabled = 1 \
             LEFT JOIN albums al ON al.id = v.album_id LEFT JOIN analysis an ON an.track_id = v.track_id \
             WHERE v.track_id IN ({marks})"
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), |row| {
            let source_id: i64 = row.get(2)?;
            let album_id: Option<i64> = row.get(5)?;
            let album_title: Option<String> = row.get(6)?;
            let album = match (album_id, album_title) {
                (Some(id), Some(title)) => Some(AlbumRef { id: AlbumId(id), title }),
                _ => None,
            };
            let sample_rate: Option<i64> = row.get(10)?;
            let bit_depth: Option<i64> = row.get(11)?;
            let channels: Option<i64> = row.get(12)?;
            let bitrate: Option<i64> = row.get(13)?;
            let format = audio_format(&row.get::<_, String>(9)?, sample_rate, bit_depth, channels, bitrate);
            let missing_since: Option<i64> = row.get(15)?;
            let missing = u8::from(missing_since.is_some());
            let kind: String = row.get(16)?;
            let downloaded: bool = row.get(18)?;
            let loudness: Option<f64> = row.get(19)?;
            let availability = if missing_since.is_some() {
                Availability::Missing
            } else if kind == "local" {
                Availability::Local
            } else if downloaded {
                Availability::Downloaded
            } else {
                Availability::Online
            };
            let class = match availability {
                Availability::Missing => 2,
                Availability::Local | Availability::Downloaded => 0,
                _ => 1,
            };
            let rank = format.rank();
            let rg_track_db: Option<f64> = row.get(20)?;
            let gain = ReplayGain {
                track_db: rg_track_db
                    .map(|value| value as f32)
                    .or_else(|| loudness.map(|value| (-18.0 - value) as f32)),
                track_peak: row.get::<_, Option<f64>>(21)?.map(|value| value as f32),
                album_db: row.get::<_, Option<f64>>(22)?.map(|value| value as f32),
                album_peak: row.get::<_, Option<f64>>(23)?.map(|value| value as f32),
            };
            let size_bytes = row
                .get::<_, Option<i64>>(14)?
                .and_then(|value| u64::try_from(value).ok());
            let disc_no = row
                .get::<_, Option<i64>>(7)?
                .and_then(|value| u16::try_from(value).ok());
            let track_no = row
                .get::<_, Option<i64>>(8)?
                .and_then(|value| u16::try_from(value).ok());
            let id: i64 = row.get(0)?;
            Ok((
                row.get::<_, i64>(1)?,
                LoadedVersion {
                    duration_ms: row.get(24)?,
                    version: TrackVersion {
                        id: VersionId(id),
                        source: SourceId(source_id),
                        item: row.get(3)?,
                        title: row.get(4)?,
                        album,
                        format,
                        size_bytes,
                        availability,
                        gain,
                    },
                    disc_no,
                    track_no,
                    missing,
                    missing_since,
                    class,
                    rank,
                    priority: row.get(17)?,
                    id,
                },
            ))
        })?;
        for row in rows {
            let (track, version) = row?;
            versions.entry(track).or_default().push(version);
        }
    }
    for (id, track) in out.iter_mut() {
        let key = *id;
        if let Some(list) = artists.remove(&key) {
            track.artists = list;
        }
        if let Some(list) = genres.remove(&key) {
            track.genres = list;
        }
        if let Some(mut list) = versions.remove(&key) {
            list.sort_by_key(|item| {
                (
                    item.missing,
                    Reverse(item.missing_since),
                    item.class,
                    Reverse(item.rank),
                    Reverse(item.priority),
                    item.id,
                )
            });
            track.disc_no = list.first().and_then(|item| item.disc_no);
            track.track_no = list.first().and_then(|item| item.track_no);
            // Existing libraries can still have a zero from the preferred version until their next scan.
            if track.duration_ms == 0 {
                track.duration_ms = list.iter().map(|item| item.duration_ms).find(|ms| *ms > 0).unwrap_or(0);
            }
            track.versions = list.into_iter().map(|item| item.version).collect();
        }
    }
    Ok(())
}

/// Loads tracks in the order of `ids`; ids that are gone are left out.
pub(crate) fn load_tracks(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Track>> {
    let mut loaded = HashMap::new();
    for chunk in ids.chunks(500) {
        load_chunk(conn, chunk, &mut loaded)?;
    }
    Ok(ids.iter().filter_map(|id| loaded.get(id).cloned()).collect())
}

impl LibraryRepo {
    pub fn track(&self, id: TrackId) -> au_contracts::rt::BoxFut<'static, Result<Track, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let loaded = db
                .read(move |conn| {
                    let tracks = load_tracks(conn, &[id.0])?;
                    Ok(tracks.into_iter().next())
                })
                .await?;
            match loaded {
                Some(track) => Ok(track),
                None => Err(not_found("track")),
            }
        })
    }

    /// Batch-load a queue page, retaining the order of the tracks still present.
    pub async fn available_tracks(&self, ids: Vec<TrackId>) -> Result<Vec<Track>, CoreError> {
        let raw: Vec<_> = ids.into_iter().map(|id| id.0).collect();
        self.db.read(move |conn| load_tracks(conn, &raw)).await
    }

    pub fn tracks_by_ids(&self, ids: Vec<TrackId>) -> au_contracts::rt::BoxFut<'static, Result<Vec<Track>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let raw: Vec<i64> = ids.into_iter().map(|id| id.0).collect();
            let expected = raw.len();
            let loaded = db.read(move |conn| load_tracks(conn, &raw)).await?;
            if loaded.len() == expected {
                Ok(loaded)
            } else {
                Err(not_found("track"))
            }
        })
    }

    pub fn tracks(
        &self,
        filter: TrackFilter,
        sort: TrackSort,
        offset: u32,
        limit: u32,
    ) -> au_contracts::rt::BoxFut<'static, Result<TrackPage, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let filter = track_filter(&filter)?;
            let order = track_order(sort);
            db.read(move |conn| {
                let count_sql = format!("SELECT count(*) FROM tracks t WHERE {}", filter.clause);
                let total: i64 = conn
                    .prepare_cached(&count_sql)?
                    .query_row(params_from_iter(filter.params.iter()), |row| row.get(0))?;
                let limit = limit.min(500);
                let page_sql = format!(
                    "SELECT t.id FROM tracks t WHERE {} ORDER BY {order} LIMIT ? OFFSET ?",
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
                let items = load_tracks(conn, &ids)?;
                Ok(TrackPage {
                    items,
                    total: u32::try_from(total).unwrap_or(u32::MAX),
                    offset,
                })
            })
            .await
        })
    }

    pub fn find_by_match_key(&self, key: &str) -> au_contracts::rt::BoxFut<'static, Result<Option<Track>, CoreError>> {
        let db = self.db.clone();
        let key = key.to_owned();
        Box::pin(async move {
            db.read(move |conn| {
                let exact: Option<i64> = conn
                    .prepare_cached("SELECT id FROM tracks WHERE match_key = ?1 AND hidden = 0 ORDER BY id LIMIT 1")?
                    .query_row([key.as_str()], |row| row.get(0))
                    .optional()?;
                let id = match exact {
                    Some(id) => Some(id),
                    None => conn
                        .prepare_cached(
                            "SELECT id FROM tracks WHERE hidden = 0 AND instr(match_key, '#') > 0 \
                             AND substr(match_key, 1, instr(match_key, '#') - 1) = ?1 ORDER BY id LIMIT 1",
                        )?
                        .query_row([key.as_str()], |row| row.get(0))
                        .optional()?,
                };
                match id {
                    Some(id) => Ok(load_tracks(conn, &[id])?.into_iter().next()),
                    None => Ok(None),
                }
            })
            .await
        })
    }

    pub fn counts(&self) -> au_contracts::rt::BoxFut<'static, Result<LibraryCounts, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(|conn| {
                let sql = format!(
                    "SELECT \
                       (SELECT count(*) FROM tracks WHERE hidden = 0), \
                       (SELECT count(*) FROM albums a WHERE {ALBUM_VISIBLE}), \
                       (SELECT count(*) FROM artists a WHERE {ARTIST_VISIBLE}), \
                       (SELECT ifnull(sum(duration_ms), 0) FROM tracks WHERE hidden = 0), \
                       (SELECT count(*) FROM tracks t JOIN analysis an ON an.track_id = t.id WHERE +t.hidden = 0)"
                );
                let row = conn.prepare_cached(&sql)?.query_row([], |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, i64>(4)?,
                    ))
                })?;
                Ok(LibraryCounts {
                    tracks: u32::try_from(row.0).unwrap_or(u32::MAX),
                    albums: u32::try_from(row.1).unwrap_or(u32::MAX),
                    artists: u32::try_from(row.2).unwrap_or(u32::MAX),
                    total_ms: u64::try_from(row.3).unwrap_or(0),
                    analysed: u32::try_from(row.4).unwrap_or(u32::MAX),
                })
            })
            .await
        })
    }
}
