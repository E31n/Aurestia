//! Reading search candidates and the rows behind the hits.

use std::cmp::Reverse;
use std::collections::HashMap;

use au_contracts::ids::{AlbumId, ArtistId, CoverId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    AlbumRef, ArtistRef, AudioFormat, Availability, Codec, MusicalKey, ReplayGain, Track, TrackState, TrackVersion,
    Trim,
};
use rusqlite::{Connection, params, params_from_iter};

pub(super) fn placeholders(count: usize) -> String {
    let mut out = String::with_capacity(count * 2);
    for index in 0..count {
        if index > 0 {
            out.push(',');
        }
        out.push('?');
    }
    out
}

pub(super) fn as_u32(value: i64) -> u32 {
    u32::try_from(value).unwrap_or(0)
}

pub(super) fn as_u16(value: i64) -> Option<u16> {
    u16::try_from(value).ok()
}

pub(super) fn fts_track_ids(conn: &Connection, expression: &str, limit: i64) -> rusqlite::Result<Vec<TrackId>> {
    let mut stmt = conn.prepare(
        "SELECT tracks_fts.rowid FROM tracks_fts JOIN tracks t ON t.id = tracks_fts.rowid \
         WHERE tracks_fts MATCH ?1 AND t.hidden = 0 LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![expression, limit], |row| row.get::<_, i64>(0))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(TrackId(row?));
    }
    Ok(ids)
}

pub(super) fn fts_lyric_ids(conn: &Connection, expression: &str, limit: i64) -> rusqlite::Result<Vec<TrackId>> {
    let mut stmt = conn.prepare(
        "SELECT lyrics_fts.rowid FROM lyrics_fts JOIN tracks t ON t.id = lyrics_fts.rowid \
         WHERE lyrics_fts MATCH ?1 AND t.hidden = 0 LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![expression, limit], |row| row.get::<_, i64>(0))?;
    let mut ids = Vec::new();
    for row in rows {
        ids.push(TrackId(row?));
    }
    Ok(ids)
}

pub(super) fn read_tracks(conn: &Connection, ids: &[TrackId]) -> rusqlite::Result<Vec<Track>> {
    let mut wanted: Vec<i64> = ids.iter().map(|id| id.0).collect();
    wanted.sort_unstable();
    wanted.dedup();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let marks = placeholders(wanted.len());

    let base_sql = format!(
        "SELECT t.id, t.title, t.album_id, al.title, t.duration_ms, t.year, t.cover_id, t.trim_start_ms, \
         t.trim_end_ms, t.added_at, COALESCE(ts.liked, 0), ts.rating, COALESCE(ts.play_count, 0), \
         COALESCE(ts.skip_count, 0), ts.last_played_at, a.bpm, a.key_pitch, a.key_minor, a.loudness_lufs \
         FROM tracks t LEFT JOIN track_state ts ON ts.track_id = t.id \
         LEFT JOIN analysis a ON a.track_id = t.id LEFT JOIN albums al ON al.id = t.album_id \
         WHERE t.hidden = 0 AND t.id IN ({marks})"
    );
    let mut bases: HashMap<i64, TrackBase> = HashMap::new();
    {
        let mut stmt = conn.prepare(&base_sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let base = TrackBase {
                id: row.get(0)?,
                title: row.get(1)?,
                album_id: row.get(2)?,
                album_title: row.get(3)?,
                duration_ms: as_u32(row.get::<_, i64>(4)?),
                year: row.get::<_, Option<i64>>(5)?.and_then(as_u16),
                cover_id: row.get(6)?,
                trim_start_ms: as_u32(row.get::<_, i64>(7)?),
                trim_end_ms: row
                    .get::<_, Option<i64>>(8)?
                    .and_then(|value| u32::try_from(value).ok()),
                added_at: row.get(9)?,
                liked: row.get::<_, i64>(10)? != 0,
                rating: row
                    .get::<_, Option<i64>>(11)?
                    .and_then(|value| u8::try_from(value).ok()),
                play_count: as_u32(row.get::<_, i64>(12)?),
                skip_count: as_u32(row.get::<_, i64>(13)?),
                last_played_at: row.get(14)?,
                bpm: row.get(15)?,
                key_pitch: row.get(16)?,
                key_minor: row.get(17)?,
                loudness_lufs: row.get(18)?,
            };
            bases.insert(base.id, base);
        }
    }
    if bases.is_empty() {
        return Ok(Vec::new());
    }

    let mut artists: HashMap<i64, Vec<ArtistRef>> = HashMap::new();
    {
        let sql = format!(
            "SELECT ta.track_id, ar.id, ar.name FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id \
             WHERE ta.track_id IN ({marks}) ORDER BY ta.track_id, ta.position"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let track_id: i64 = row.get(0)?;
            let artist = ArtistRef {
                id: ArtistId(row.get(1)?),
                name: row.get(2)?,
            };
            artists.entry(track_id).or_default().push(artist);
        }
    }

    let mut genres: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let sql = format!(
            "SELECT tg.track_id, g.name FROM track_genres tg JOIN genres g ON g.id = tg.genre_id \
             WHERE tg.track_id IN ({marks}) ORDER BY tg.track_id, g.name COLLATE NOCASE, g.id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let track_id: i64 = row.get(0)?;
            let name: String = row.get(1)?;
            genres.entry(track_id).or_default().push(name);
        }
    }

    let mut versions: HashMap<i64, Vec<VersionEntry>> = HashMap::new();
    {
        let sql = format!(
            "SELECT v.track_id, v.id, v.source_id, v.item, v.title, v.album_id, al.title, v.disc_no, v.track_no, \
             v.codec, v.sample_rate_hz, v.bit_depth, v.channels, v.bitrate_kbps, v.size_bytes, v.missing_since, \
             v.rg_track_db, v.rg_track_peak, v.rg_album_db, v.rg_album_peak, s.kind, s.priority, \
             (SELECT d.state FROM downloads d WHERE d.version_id = v.id) \
             FROM track_versions v JOIN sources s ON s.id = v.source_id LEFT JOIN albums al ON al.id = v.album_id \
             WHERE s.enabled = 1 AND v.track_id IN ({marks})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(params_from_iter(wanted.iter().copied()))?;
        while let Some(row) = rows.next()? {
            let track_id: i64 = row.get(0)?;
            let loudness = bases.get(&track_id).and_then(|base| base.loudness_lufs);
            let missing: Option<i64> = row.get(15)?;
            let codec: String = row.get(9)?;
            let source_kind: String = row.get(20)?;
            let download_state: Option<String> = row.get(22)?;
            let availability = if missing.is_some() {
                Availability::Missing
            } else if source_kind.eq_ignore_ascii_case("local") {
                Availability::Local
            } else if download_state.as_deref() == Some("done") {
                Availability::Downloaded
            } else {
                Availability::Online
            };
            let class = match availability {
                Availability::Missing => 2,
                Availability::Local | Availability::Downloaded => 0,
                _ => 1,
            };
            let album_id: Option<i64> = row.get(5)?;
            let album_title: Option<String> = row.get(6)?;
            let album = album_id.and_then(|id| album_title.map(|title| AlbumRef { id: AlbumId(id), title }));
            let format = AudioFormat {
                codec: parse_codec(&codec),
                sample_rate_hz: row
                    .get::<_, Option<i64>>(10)?
                    .and_then(|value| u32::try_from(value).ok()),
                bit_depth: row
                    .get::<_, Option<i64>>(11)?
                    .and_then(|value| u8::try_from(value).ok()),
                channels: row
                    .get::<_, Option<i64>>(12)?
                    .and_then(|value| u8::try_from(value).ok()),
                bitrate_kbps: row
                    .get::<_, Option<i64>>(13)?
                    .and_then(|value| u32::try_from(value).ok()),
            };
            let size_bytes = row
                .get::<_, Option<i64>>(14)?
                .and_then(|value| u64::try_from(value).ok());
            let rg_track_db: Option<f32> = row.get(16)?;
            let track_db = rg_track_db.or_else(|| loudness.map(|lufs| -18.0 - lufs));
            let gain = ReplayGain {
                track_db,
                track_peak: row.get(17)?,
                album_db: row.get(18)?,
                album_peak: row.get(19)?,
            };
            let version = TrackVersion {
                id: VersionId(row.get(1)?),
                source: SourceId(row.get(2)?),
                item: row.get(3)?,
                title: row.get(4)?,
                album,
                format,
                size_bytes,
                availability,
                gain,
            };
            let priority = i32::try_from(row.get::<_, i64>(21)?).unwrap_or(0);
            versions.entry(track_id).or_default().push(VersionEntry {
                version,
                class,
                priority,
                disc_no: row.get::<_, Option<i64>>(7)?.and_then(as_u16),
                track_no: row.get::<_, Option<i64>>(8)?.and_then(as_u16),
            });
        }
    }

    let mut built: HashMap<i64, Track> = HashMap::with_capacity(bases.len());
    for (id, base) in bases {
        let mut rows = versions.remove(&id).unwrap_or_default();
        rows.sort_by_key(|row| {
            (
                row.class,
                Reverse(row.version.format.rank()),
                Reverse(row.priority),
                row.version.id.0,
            )
        });
        let disc_no = rows.first().and_then(|row| row.disc_no);
        let track_no = rows.first().and_then(|row| row.track_no);
        let best_album = rows.first().and_then(|row| row.version.album.clone());
        let base_album = match (base.album_id, base.album_title) {
            (Some(album_id), Some(title)) => Some(AlbumRef {
                id: AlbumId(album_id),
                title,
            }),
            _ => None,
        };
        let album = if rows.is_empty() { base_album } else { best_album };
        let version_list: Vec<TrackVersion> = rows.into_iter().map(|row| row.version).collect();
        let key = base
            .key_pitch
            .and_then(|pitch| u8::try_from(pitch).ok())
            .map(|pitch_class| MusicalKey {
                pitch_class,
                minor: base.key_minor.unwrap_or(0) != 0,
            });
        let track = Track {
            id: TrackId(base.id),
            title: base.title,
            artists: artists.remove(&base.id).unwrap_or_default(),
            album,
            disc_no,
            track_no,
            year: base.year,
            genres: genres.remove(&base.id).unwrap_or_default(),
            duration_ms: base.duration_ms,
            cover: base.cover_id.map(CoverId),
            versions: version_list,
            state: TrackState {
                liked: base.liked,
                rating: base.rating,
                play_count: base.play_count,
                skip_count: base.skip_count,
                last_played_at: base.last_played_at,
                added_at: base.added_at,
            },
            trim: Trim {
                start_ms: base.trim_start_ms,
                end_ms: base.trim_end_ms,
            },
            bpm: base.bpm,
            key,
        };
        built.insert(id, track);
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(track) = built.remove(&id.0) {
            out.push(track);
        }
    }
    Ok(out)
}

struct TrackBase {
    id: i64,
    title: String,
    album_id: Option<i64>,
    album_title: Option<String>,
    duration_ms: u32,
    year: Option<u16>,
    cover_id: Option<i64>,
    trim_start_ms: u32,
    trim_end_ms: Option<u32>,
    added_at: i64,
    liked: bool,
    rating: Option<u8>,
    play_count: u32,
    skip_count: u32,
    last_played_at: Option<i64>,
    bpm: Option<f32>,
    key_pitch: Option<i64>,
    key_minor: Option<i64>,
    loudness_lufs: Option<f32>,
}

struct VersionEntry {
    version: TrackVersion,
    class: u8,
    priority: i32,
    disc_no: Option<u16>,
    track_no: Option<u16>,
}

fn parse_codec(raw: &str) -> Codec {
    match raw.to_ascii_lowercase().as_str() {
        "flac" => Codec::Flac,
        "alac" => Codec::Alac,
        "wav" | "wave" => Codec::Wav,
        "aiff" | "aif" => Codec::Aiff,
        "mp3" => Codec::Mp3,
        "aac" => Codec::Aac,
        "heaac" | "he-aac" | "he_aac" => Codec::HeAac,
        "opus" => Codec::Opus,
        "vorbis" | "ogg" => Codec::Vorbis,
        _ => Codec::Other,
    }
}
