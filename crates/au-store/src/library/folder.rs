//! Browsing one source by folder, as the disk has it.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{FolderEntry, FolderPage, TrackPage};
use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use rusqlite::{Connection, params};

use super::tracks::load_tracks;
use super::{LibraryRepo, not_found};

pub(super) fn normalize_path(value: &str) -> String {
    value.replace('\\', "/").trim_matches('/').to_owned()
}

const FOLDER_BASE: &str = "SELECT track_versions.track_id, ltrim(replace(path, '\\', '/'), '/') \
    FROM track_versions \
    JOIN tracks t ON t.id = track_versions.track_id \
    JOIN sources s ON s.id = track_versions.source_id \
    WHERE track_versions.source_id = ?1 AND path IS NOT NULL AND track_versions.missing_since IS NULL \
      AND s.enabled = 1 AND +t.hidden = 0";

type Paths = Vec<(i64, String)>;

pub(super) fn folder_rows(conn: &Connection, source: SourceId, prefix: &str) -> rusqlite::Result<Option<Paths>> {
    let exists: bool = conn
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM sources WHERE id = ?1)")?
        .query_row([source.0], |row| row.get(0))?;
    if !exists {
        return Ok(None);
    }
    let rows: Vec<(i64, String)> = if prefix.is_empty() {
        let sql = format!("{FOLDER_BASE} ORDER BY ltrim(replace(path, '\\', '/'), '/'), track_versions.id");
        let mut stmt = conn.prepare_cached(&sql)?;
        stmt.query_map([source.0], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        let sql = format!(
            "{FOLDER_BASE} AND ltrim(replace(path, '\\', '/'), '/') >= ?2 \
             AND ltrim(replace(path, '\\', '/'), '/') < ?3 \
             ORDER BY ltrim(replace(path, '\\', '/'), '/'), track_versions.id"
        );
        let lower = format!("{prefix}/");
        let upper = format!("{prefix}0");
        let mut stmt = conn.prepare_cached(&sql)?;
        stmt.query_map(params![source.0, lower, upper], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    Ok(Some(rows))
}

fn read_folder(
    conn: &Connection,
    source: SourceId,
    prefix: &str,
    offset: u32,
    limit: u32,
) -> rusqlite::Result<Option<FolderPage>> {
    let Some(rows) = folder_rows(conn, source, prefix)? else {
        return Ok(None);
    };
    let mut folders: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    let mut direct: Vec<i64> = Vec::new();
    let mut direct_seen: BTreeSet<i64> = BTreeSet::new();
    for (track_id, norm) in rows {
        let relative = if prefix.is_empty() {
            norm.as_str()
        } else {
            let with_slash = format!("{prefix}/");
            match norm.strip_prefix(&with_slash) {
                Some(rest) => rest,
                None => continue,
            }
        };
        if relative.is_empty() {
            continue;
        }
        if let Some((folder, _rest)) = relative.split_once('/')
            && !folder.is_empty()
        {
            folders.entry(folder.to_owned()).or_default().insert(track_id);
        } else if !relative.contains('/') && direct_seen.insert(track_id) {
            direct.push(track_id);
        }
    }
    let folder_entries: Vec<FolderEntry> = folders
        .into_iter()
        .map(|(name, tracks)| {
            let path = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            FolderEntry {
                name,
                path,
                tracks: u32::try_from(tracks.len()).unwrap_or(u32::MAX),
            }
        })
        .collect();
    let total_len = direct.len();
    let total = u32::try_from(total_len).unwrap_or(u32::MAX);
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let take = usize::try_from(limit.min(500)).unwrap_or(0);
    let page_ids: Vec<i64> = if start < total_len {
        direct[start..start.saturating_add(take).min(total_len)].to_vec()
    } else {
        Vec::new()
    };
    let items = load_tracks(conn, &page_ids)?;
    let parent = if prefix.is_empty() {
        None
    } else {
        Some(match prefix.rsplit_once('/') {
            Some((parent, _)) => parent.to_owned(),
            None => String::new(),
        })
    };
    Ok(Some(FolderPage {
        path: prefix.to_owned(),
        parent,
        folders: folder_entries,
        tracks: TrackPage { items, total, offset },
    }))
}

impl LibraryRepo {
    pub fn folder(
        &self,
        source: SourceId,
        path: String,
        offset: u32,
        limit: u32,
    ) -> au_contracts::rt::BoxFut<'static, Result<FolderPage, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let prefix = normalize_path(&path);
            db.read(move |conn| -> rusqlite::Result<Result<FolderPage, CoreError>> {
                match read_folder(conn, source, &prefix, offset, limit)? {
                    Some(page) => Ok(Ok(page)),
                    None => Ok(Err(not_found("source"))),
                }
            })
            .await?
        })
    }
}
