//! Saved songs: what is queued, how far it got and where it lies.

use au_contracts::engine::{DownloadState, Quality};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{UnixMs, VersionId};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;

/// One row of `downloads`.
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadRecord {
    pub version: VersionId,
    pub state: DownloadState,
    pub quality: Quality,
    pub path: Option<String>,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
    pub error: Option<CoreError>,
    pub created_at: UnixMs,
}

struct RawDownload {
    version: i64,
    state: String,
    quality: String,
    path: Option<String>,
    bytes_done: i64,
    bytes_total: Option<i64>,
    error: Option<String>,
    created_at: i64,
}

fn raw_download(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawDownload> {
    Ok(RawDownload {
        version: row.get(0)?,
        state: row.get(1)?,
        quality: row.get(2)?,
        path: row.get(3)?,
        bytes_done: row.get(4)?,
        bytes_total: row.get(5)?,
        error: row.get(6)?,
        created_at: row.get(7)?,
    })
}

fn state_text(state: DownloadState) -> Result<&'static str, CoreError> {
    match state {
        DownloadState::Queued => Ok("queued"),
        DownloadState::Running => Ok("running"),
        DownloadState::Done => Ok("done"),
        DownloadState::Failed => Ok("failed"),
        DownloadState::Paused => Ok("paused"),
        _ => Err(invalid("unknown download state")),
    }
}

fn parse_state(text: &str) -> Result<DownloadState, CoreError> {
    match text {
        "queued" => Ok(DownloadState::Queued),
        "running" => Ok(DownloadState::Running),
        "done" => Ok(DownloadState::Done),
        "failed" => Ok(DownloadState::Failed),
        "paused" => Ok(DownloadState::Paused),
        _ => Err(corrupt("stored download has an unknown state")),
    }
}

fn quality_text(quality: Quality) -> Result<&'static str, CoreError> {
    match quality {
        Quality::Original => Ok("original"),
        Quality::Kbps320 => Ok("kbps320"),
        Quality::Kbps256 => Ok("kbps256"),
        Quality::Kbps192 => Ok("kbps192"),
        Quality::Kbps128 => Ok("kbps128"),
        Quality::Kbps96 => Ok("kbps96"),
        _ => Err(invalid("unknown download quality")),
    }
}

fn parse_quality(text: &str) -> Result<Quality, CoreError> {
    match text {
        "original" => Ok(Quality::Original),
        "kbps320" => Ok(Quality::Kbps320),
        "kbps256" => Ok(Quality::Kbps256),
        "kbps192" => Ok(Quality::Kbps192),
        "kbps128" => Ok(Quality::Kbps128),
        "kbps96" => Ok(Quality::Kbps96),
        _ => Err(corrupt("stored download has an unknown quality")),
    }
}

fn parse_error(text: Option<String>) -> Option<CoreError> {
    let text = text?;
    match serde_json::from_str::<CoreError>(&text) {
        Ok(error) => Some(error),
        Err(_) => Some(CoreError::new(ErrorCode::Internal, text)),
    }
}

fn parse_download(raw: RawDownload) -> Result<DownloadRecord, CoreError> {
    Ok(DownloadRecord {
        version: VersionId(raw.version),
        state: parse_state(&raw.state)?,
        quality: parse_quality(&raw.quality)?,
        path: raw.path,
        bytes_done: u64::try_from(raw.bytes_done).unwrap_or(0),
        bytes_total: raw.bytes_total.and_then(|value| u64::try_from(value).ok()),
        error: parse_error(raw.error),
        created_at: raw.created_at,
    })
}

fn invalid(message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

fn corrupt(message: &str) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, message)
}

impl MediaRepo {
    /// Every download, oldest first.
    pub fn downloads(&self) -> BoxFut<'static, Result<Vec<DownloadRecord>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let rows = db
                .read(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT version_id, state, quality, path, bytes_done, bytes_total, error, created_at \
                         FROM downloads ORDER BY created_at, version_id",
                    )?;
                    let rows = stmt.query_map([], raw_download)?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                })
                .await?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                out.push(parse_download(row)?);
            }
            Ok(out)
        })
    }

    /// One download, if there is one for this version.
    pub fn download(&self, version: VersionId) -> BoxFut<'static, Result<Option<DownloadRecord>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let raw = db
                .read(move |conn| {
                    conn.query_row(
                        "SELECT version_id, state, quality, path, bytes_done, bytes_total, error, created_at \
                         FROM downloads WHERE version_id = ?1",
                        [version.0],
                        raw_download,
                    )
                    .optional()
                })
                .await?;
            raw.map(parse_download).transpose()
        })
    }

    /// Adds or replaces a download.
    pub fn save_download(&self, record: DownloadRecord) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let DownloadRecord {
                version,
                state,
                quality,
                path,
                bytes_done,
                bytes_total,
                error,
                created_at,
            } = record;
            let version = version.0;
            let state = state_text(state)?;
            let quality = quality_text(quality)?;
            let bytes_done = i64::try_from(bytes_done).unwrap_or(i64::MAX);
            let bytes_total = bytes_total.map(|value| i64::try_from(value).unwrap_or(i64::MAX));
            let error = match error {
                Some(error) => Some(
                    serde_json::to_string(&error)
                        .map_err(|err| CoreError::new(ErrorCode::Internal, err.to_string()))?,
                ),
                None => None,
            };
            db.write::<Result<(), CoreError>>("media.save_download", move |tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM track_versions WHERE id = ?1)",
                    [version],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such version")));
                }
                tx.execute(
                    "INSERT INTO downloads(version_id, state, quality, path, bytes_done, bytes_total, error, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) \
                     ON CONFLICT(version_id) DO UPDATE SET state = excluded.state, quality = excluded.quality, \
                     path = excluded.path, bytes_done = excluded.bytes_done, bytes_total = excluded.bytes_total, \
                     error = excluded.error, created_at = excluded.created_at",
                    params![version, state, quality, path, bytes_done, bytes_total, error, created_at],
                )?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Removes a download and answers the path its file had, so the caller can delete it.
    pub fn remove_download(&self, version: VersionId) -> BoxFut<'static, Result<Option<String>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Option<String>>("media.remove_download", move |tx| {
                let path: Option<Option<String>> = tx
                    .query_row(
                        "SELECT path FROM downloads WHERE version_id = ?1",
                        [version.0],
                        |row| row.get::<_, Option<String>>(0),
                    )
                    .optional()?;
                tx.execute("DELETE FROM downloads WHERE version_id = ?1", [version.0])?;
                Ok(path.flatten())
            })
            .await
        })
    }
}
