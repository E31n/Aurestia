//! Reading playlist headers and changing them.

use au_contracts::engine::SmartRules;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{CoverId, PlaylistId, SourceId, UnixMs};
use au_contracts::model::{Playlist, PlaylistKind, SyncState};
use au_contracts::rt::BoxFut;
use rusqlite::{Connection, OptionalExtension, params};

use super::{NewPlaylist, PlaylistRepo, PlaylistSyncInfo, corrupted, not_found};

const PLAYLIST_SELECT: &str = "SELECT p.id, p.name, p.kind, p.source_id, p.cover_id, p.sync, p.updated_at, p.rules_json, \
    (SELECT COUNT(*) FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = p.id AND +t.hidden = 0), \
    (SELECT COALESCE(SUM(t.duration_ms), 0) FROM playlist_items pi JOIN tracks t ON t.id = pi.track_id WHERE pi.playlist_id = p.id AND +t.hidden = 0) \
    FROM playlists p";

/// Loads playlists in the order of `ids`; ids that are gone are left out.
pub(crate) fn load_playlists(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Playlist>> {
    let mut stmt = conn.prepare_cached(&format!("{PLAYLIST_SELECT} WHERE p.id = ?1"))?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        out.extend(stmt.query_row([id], read_playlist).optional()?);
    }
    Ok(out)
}

impl PlaylistRepo {
    /// Pick one effective source per recording. A matching server copy takes
    /// precedence for sync, then a local version, then the earliest other copy.
    /// Omit the whole summary if even one visible song lacks a playable source.
    /// The UI treats a missing summary for a nonempty list as unknown and disables Share.
    pub async fn sources(&self) -> Result<Vec<(PlaylistId, Vec<SourceId>)>, CoreError> {
        self.db
            .read(|conn| {
                let mut stmt = conn.prepare(
                    "WITH effective AS (
                    SELECT i.playlist_id, coalesce(
                        min(CASE WHEN s.id = p.source_id THEN s.id END),
                        min(CASE WHEN s.kind = 'local' THEN s.id END),
                        min(s.id)
                    ) AS chosen
                    FROM playlist_items i JOIN playlists p ON p.id = i.playlist_id
                    JOIN tracks t ON t.id = i.track_id AND t.hidden = 0
                    LEFT JOIN track_versions v ON v.track_id = i.track_id AND v.missing_since IS NULL
                    LEFT JOIN sources s ON s.id = v.source_id AND s.enabled
                    WHERE p.kind = 'manual'
                    GROUP BY i.playlist_id, i.track_id
                )
                SELECT DISTINCT playlist_id, chosen FROM effective
                WHERE playlist_id NOT IN (SELECT playlist_id FROM effective WHERE chosen IS NULL)
                ORDER BY playlist_id, chosen",
                )?;
                let rows = stmt.query_map([], |row| Ok((PlaylistId(row.get(0)?), SourceId(row.get(1)?))))?;
                let mut groups = std::collections::BTreeMap::<_, Vec<_>>::new();
                for row in rows {
                    let (playlist, source) = row?;
                    groups.entry(playlist).or_default().push(source);
                }
                Ok(groups.into_iter().collect())
            })
            .await
    }

    /// A remote playlist can project its own recordings plus local-only
    /// additions. Never upload a subset when another server is required.
    pub async fn needs_other_server(&self, id: PlaylistId, source: SourceId) -> Result<bool, CoreError> {
        self.db
            .read(move |conn| {
                conn.query_row(
                    "SELECT EXISTS (
                    SELECT 1 FROM playlist_items i
                    WHERE i.playlist_id = ?1 AND EXISTS (
                        SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id
                        WHERE v.track_id = i.track_id AND s.kind <> 'local' AND s.id <> ?2
                    ) AND NOT EXISTS (
                        SELECT 1 FROM track_versions v JOIN sources s ON s.id = v.source_id
                        WHERE v.track_id = i.track_id AND v.missing_since IS NULL
                          AND s.enabled AND (s.id = ?2 OR s.kind = 'local')
                    )
                )",
                    params![id.0, source.0],
                    |row| row.get(0),
                )
            })
            .await
    }

    /// Every playlist, by name.
    pub fn list(&self) -> BoxFut<'static, Result<Vec<Playlist>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read::<Vec<Playlist>>(|conn| {
                let mut stmt = conn.prepare(&format!("{PLAYLIST_SELECT} ORDER BY p.name COLLATE NOCASE, p.id"))?;
                let rows = stmt.query_map([], read_playlist)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
        })
    }

    pub fn create(&self, playlist: NewPlaylist, now: UnixMs) -> BoxFut<'static, Result<PlaylistId, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let rules_json = match playlist.rules {
                Some(rules) => Some(serde_json::to_string(&rules).map_err(|err| {
                    CoreError::new(ErrorCode::Internal, format!("could not store playlist rules: {err}"))
                })?),
                None => None,
            };
            let name = playlist.name;
            let kind = kind_text(playlist.kind);
            let source = playlist.source;
            let sync = sync_text(playlist.sync);
            db.write::<Result<PlaylistId, CoreError>>("create playlist", move |tx| {
                tx.execute(
                    "INSERT INTO playlists(name, kind, source_id, rules_json, sync, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        name.as_str(),
                        kind,
                        source.map(|source| source.0),
                        rules_json.as_deref(),
                        sync,
                        now,
                    ],
                )?;
                Ok(Ok(PlaylistId(tx.last_insert_rowid())))
            })
            .await?
        })
    }

    pub fn rename(&self, id: PlaylistId, name: &str, now: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let name = name.to_owned();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("rename playlist", move |tx| {
                let changed = tx.execute(
                    "UPDATE playlists SET name = ?1, updated_at = ?2 WHERE id = ?3",
                    params![name, now, id.0],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("playlist")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    pub fn delete(&self, id: PlaylistId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("delete playlist", move |tx| {
                let changed = tx.execute("DELETE FROM playlists WHERE id = ?1", [id.0])?;
                if changed == 0 {
                    return Ok(Err(not_found("playlist")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    pub fn set_sync(&self, id: PlaylistId, sync: SyncState, now: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("set playlist sync", move |tx| {
                let changed = tx.execute(
                    "UPDATE playlists SET sync = ?1, updated_at = ?2 WHERE id = ?3",
                    params![sync_text(sync), now, id.0],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("playlist")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    pub fn sync_info(&self, id: PlaylistId) -> BoxFut<'static, Result<PlaylistSyncInfo, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read::<Result<PlaylistSyncInfo, CoreError>>(move |conn| {
                conn.query_row(
                    "SELECT source_id, remote_key, remote_rev, base_json FROM playlists WHERE id = ?1",
                    [id.0],
                    |row| {
                        Ok(PlaylistSyncInfo {
                            source: row.get::<_, Option<i64>>(0)?.map(SourceId),
                            remote_key: row.get(1)?,
                            remote_rev: row.get(2)?,
                            base_json: row.get(3)?,
                        })
                    },
                )
                .optional()
                .map(|found| found.ok_or_else(|| not_found("playlist")))
            })
            .await?
        })
    }

    pub fn set_sync_info(
        &self,
        id: PlaylistId,
        info: PlaylistSyncInfo,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("set playlist sync info", move |tx| {
                let changed = tx.execute(
                    "UPDATE playlists SET source_id = ?1, remote_key = ?2, remote_rev = ?3, base_json = ?4, updated_at = ?5 WHERE id = ?6",
                    params![
                        info.source.map(|source| source.0),
                        info.remote_key.as_deref(),
                        info.remote_rev.as_deref(),
                        info.base_json.as_deref(),
                        now,
                        id.0,
                    ],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("playlist")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    pub fn find_by_remote(
        &self,
        source: SourceId,
        key: &str,
    ) -> BoxFut<'static, Result<Option<PlaylistId>, CoreError>> {
        let db = self.db.clone();
        let key = key.to_owned();
        Box::pin(async move {
            db.read::<Option<PlaylistId>>(move |conn| {
                conn.query_row(
                    "SELECT id FROM playlists WHERE source_id = ?1 AND remote_key = ?2",
                    params![source.0, key],
                    |row| Ok(PlaylistId(row.get(0)?)),
                )
                .optional()
            })
            .await
        })
    }

    /// Creates or updates a smart playlist with its rules.
    pub fn save_smart(
        &self,
        id: Option<PlaylistId>,
        name: &str,
        rules: &SmartRules,
        now: UnixMs,
    ) -> BoxFut<'static, Result<PlaylistId, CoreError>> {
        let name = name.to_owned();
        let rules = rules.clone();
        let db = self.db.clone();
        Box::pin(async move {
            let json = serde_json::to_string(&rules)
                .map_err(|err| CoreError::new(ErrorCode::Internal, format!("could not store playlist rules: {err}")))?;
            db.write::<Result<PlaylistId, CoreError>>("save smart playlist", move |tx| {
                // Check references on the writer. Two simultaneous edits must not be able to create a cycle.
                let target = if let Some(id) = id {
                    let smart: Option<bool> = tx.query_row(
                        "SELECT kind = 'smart' FROM playlists WHERE id = ?", [id.0], |row| row.get(0),
                    ).optional()?;
                    match smart {
                        Some(true) => id,
                        Some(false) => return Ok(Err(CoreError::new(ErrorCode::InvalidInput, "expected a smart playlist"))),
                        None => return Ok(Err(not_found("playlist"))),
                    }
                } else {
                    // Even a new list can be named by a dangling reference. Check its actual allocated id.
                    tx.execute_batch("SAVEPOINT new_smart")?;
                    tx.execute(
                        "INSERT INTO playlists(name, kind, rules_json, sync, updated_at) VALUES (?, 'smart', ?, 'localOnly', ?)",
                        params![name, json, now],
                    )?;
                    PlaylistId(tx.last_insert_rowid())
                };
                if crate::smart::cyclic(tx, target, &rules)? {
                    if id.is_none() {
                        tx.execute_batch("ROLLBACK TO new_smart; RELEASE new_smart")?;
                    }
                    return Ok(Err(CoreError::new(ErrorCode::Conflict, "InPlaylist would create a loop")));
                }
                if id.is_some() {
                    tx.execute(
                        "UPDATE playlists SET name = ?, rules_json = ?, updated_at = ? WHERE id = ?",
                        params![name, json, now, target.0],
                    )?;
                } else {
                    tx.execute_batch("RELEASE new_smart")?;
                }
                Ok(Ok(target))
            })
            .await?
        })
    }
}

fn read_playlist(row: &rusqlite::Row<'_>) -> rusqlite::Result<Playlist> {
    let kind: String = row.get(2)?;
    let sync: String = row.get(5)?;
    let rules_json: Option<String> = row.get(7)?;
    let rules = rules_json
        .as_deref()
        .and_then(|text| serde_json::from_str::<SmartRules>(text).ok());
    let duration_ms: i64 = row.get(9)?;
    Ok(Playlist {
        id: PlaylistId(row.get(0)?),
        name: row.get(1)?,
        kind: parse_kind(&kind)?,
        track_count: row.get(8)?,
        duration_ms: u64::try_from(duration_ms).unwrap_or(0),
        cover: row.get::<_, Option<i64>>(4)?.map(CoverId),
        source: row.get::<_, Option<i64>>(3)?.map(SourceId),
        sync: parse_sync(&sync)?,
        updated_at: row.get(6)?,
        rules,
    })
}

fn kind_text(kind: PlaylistKind) -> &'static str {
    match kind {
        PlaylistKind::Manual => "manual",
        PlaylistKind::Smart => "smart",
        PlaylistKind::Mix => "mix",
        _ => "manual",
    }
}

fn parse_kind(text: &str) -> rusqlite::Result<PlaylistKind> {
    match text {
        "manual" => Ok(PlaylistKind::Manual),
        "smart" => Ok(PlaylistKind::Smart),
        "mix" => Ok(PlaylistKind::Mix),
        other => Err(corrupted(&format!("unknown playlist kind: {other}"))),
    }
}

fn sync_text(sync: SyncState) -> &'static str {
    match sync {
        SyncState::LocalOnly => "localOnly",
        SyncState::Synced => "synced",
        SyncState::Pending => "pending",
        SyncState::Conflict => "conflict",
        _ => "localOnly",
    }
}

fn parse_sync(text: &str) -> rusqlite::Result<SyncState> {
    match text {
        "localOnly" => Ok(SyncState::LocalOnly),
        "synced" => Ok(SyncState::Synced),
        "pending" => Ok(SyncState::Pending),
        "conflict" => Ok(SyncState::Conflict),
        other => Err(corrupted(&format!("unknown playlist sync state: {other}"))),
    }
}
