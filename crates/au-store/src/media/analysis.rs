//! Analysis results: tempo, key, loudness and the features that compare songs.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, UnixMs, VersionId};
use au_contracts::model::MusicalKey;
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;

/// The analysis of one track.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackAnalysis {
    pub track: TrackId,
    pub algo_version: u32,
    pub features: Option<Vec<u8>>,
    pub bpm: Option<f32>,
    pub beat_grid: Option<Vec<u8>>,
    pub key: Option<MusicalKey>,
    pub loudness_lufs: Option<f32>,
    pub silence_head_ms: Option<u32>,
    pub silence_tail_ms: Option<u32>,
    pub analysed_at: UnixMs,
    pub peaks: Option<Vec<u8>>,
}

/// A version that can be analysed without downloading anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnalysisTarget {
    pub track: TrackId,
    pub version: VersionId,
    pub path: String,
}

fn raw_analysis(row: &rusqlite::Row<'_>) -> rusqlite::Result<TrackAnalysis> {
    let key_pitch: Option<i64> = row.get(4)?;
    let key_minor: Option<i64> = row.get(5)?;
    let key = match (key_pitch, key_minor) {
        (Some(pitch), Some(minor)) => u8::try_from(pitch).ok().map(|pitch_class| MusicalKey {
            pitch_class,
            minor: minor != 0,
        }),
        _ => None,
    };
    Ok(TrackAnalysis {
        track: TrackId(row.get(0)?),
        algo_version: u32::try_from(row.get::<_, i64>(1)?).unwrap_or(0),
        features: row.get(2)?,
        bpm: row.get::<_, Option<f64>>(3)?.map(|value| value as f32),
        key,
        beat_grid: row.get(6)?,
        loudness_lufs: row.get::<_, Option<f64>>(7)?.map(|value| value as f32),
        silence_head_ms: row
            .get::<_, Option<i64>>(8)?
            .and_then(|value| u32::try_from(value).ok()),
        silence_tail_ms: row
            .get::<_, Option<i64>>(9)?
            .and_then(|value| u32::try_from(value).ok()),
        analysed_at: row.get(10)?,
        peaks: row.get(11)?,
    })
}

impl MediaRepo {
    /// The analysis of one track, if it has been analysed.
    pub fn analysis(&self, track: TrackId) -> BoxFut<'static, Result<Option<TrackAnalysis>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT track_id, algo_version, features, bpm, key_pitch, key_minor, beat_grid, \
                            loudness_lufs, silence_head_ms, silence_tail_ms, analysed_at, peaks \
                     FROM analysis WHERE track_id = ?1",
                    [track.0],
                    raw_analysis,
                )
                .optional()
            })
            .await
        })
    }

    /// Saves or replaces the analysis of a track.
    pub fn save_analysis(&self, analysis: TrackAnalysis) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let track = analysis.track.0;
            let algo_version = i64::from(analysis.algo_version);
            let features = analysis.features;
            let bpm = analysis.bpm.map(f64::from);
            let beat_grid = analysis.beat_grid;
            let (key_pitch, key_minor) = match analysis.key {
                Some(key) => (
                    Some(i64::from(key.pitch_class)),
                    Some(if key.minor { 1i64 } else { 0i64 }),
                ),
                None => (None, None),
            };
            let loudness_lufs = analysis.loudness_lufs.map(f64::from);
            let silence_head_ms = analysis.silence_head_ms.map(i64::from);
            let silence_tail_ms = analysis.silence_tail_ms.map(i64::from);
            let analysed_at = analysis.analysed_at;
            db.write::<Result<(), CoreError>>("media.save_analysis", move |tx| {
                let exists: bool =
                    tx.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)", [track], |row| {
                        row.get(0)
                    })?;
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such track")));
                }
                tx.execute(
                    "INSERT INTO analysis(track_id, algo_version, features, bpm, beat_grid, key_pitch, key_minor, \
                     loudness_lufs, silence_head_ms, silence_tail_ms, analysed_at, peaks) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) \
                     ON CONFLICT(track_id) DO UPDATE SET algo_version = excluded.algo_version, \
                     features = excluded.features, bpm = excluded.bpm, beat_grid = excluded.beat_grid, \
                     key_pitch = excluded.key_pitch, key_minor = excluded.key_minor, \
                     loudness_lufs = excluded.loudness_lufs, silence_head_ms = excluded.silence_head_ms, \
                     silence_tail_ms = excluded.silence_tail_ms, analysed_at = excluded.analysed_at, \
                     peaks = excluded.peaks",
                    params![
                        track,
                        algo_version,
                        features,
                        bpm,
                        beat_grid,
                        key_pitch,
                        key_minor,
                        loudness_lufs,
                        silence_head_ms,
                        silence_tail_ms,
                        analysed_at,
                        analysis.peaks,
                    ],
                )?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Tracks without an analysis of `algo_version`, each with the first version that has a local file or a finished
    /// download. A server track that is only online is not offered.
    pub fn pending_analysis(
        &self,
        algo_version: u32,
        limit: u32,
    ) -> BoxFut<'static, Result<Vec<AnalysisTarget>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt = conn.prepare(
                    // `path` comes from the row that has the smallest version.
                    "SELECT t.id, min(v.id), COALESCE(v.path, d.path) FROM tracks t \
                     JOIN track_versions v ON v.track_id = t.id AND v.missing_since IS NULL \
                     JOIN sources s ON s.id = v.source_id AND s.enabled \
                     LEFT JOIN downloads d ON d.version_id = v.id AND d.state = 'done' \
                     LEFT JOIN analysis an ON an.track_id = t.id \
                     WHERE +t.hidden = 0 AND an.algo_version IS NOT ?1 AND COALESCE(v.path, d.path) IS NOT NULL \
                     GROUP BY t.id ORDER BY t.id LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![i64::from(algo_version), i64::from(limit)], |row| {
                    Ok(AnalysisTarget {
                        track: TrackId(row.get(0)?),
                        version: VersionId(row.get(1)?),
                        path: row.get(2)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
        })
    }
}

impl MediaRepo {
    /// Snapshot the work as ids only. A server's path may refer to a file on
    /// the server, so only a completed download makes that version eligible.
    pub fn analysis_queue(&self, algo_version: u32) -> BoxFut<'static, Result<Vec<TrackId>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT t.id FROM tracks t \
                     LEFT JOIN track_state st ON st.track_id = t.id \
                     LEFT JOIN analysis an ON an.track_id = t.id \
                     WHERE t.hidden = 0 AND an.algo_version IS NOT ?1 AND EXISTS (\
                         SELECT 1 FROM track_versions v \
                         JOIN sources s ON s.id = v.source_id AND s.enabled \
                         LEFT JOIN downloads d ON d.version_id = v.id AND d.state = 'done' \
                         WHERE v.track_id = t.id AND v.missing_since IS NULL \
                           AND (s.kind = 'local' OR d.path IS NOT NULL)\
                     ) ORDER BY st.last_played_at DESC, t.added_at DESC, t.id",
                )?;
                let rows = stmt.query_map([i64::from(algo_version)], |row| row.get(0).map(TrackId))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
        })
    }
}
