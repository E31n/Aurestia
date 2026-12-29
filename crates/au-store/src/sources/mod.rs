//! Where the music comes from: every source with its settings, and how far it was scanned.
//!
//! Passwords are in the keychain of the platform, never here. Switching a source on or off and removing it changes what
//! its songs show, so that is done by [`LibraryRepo`](crate::library::LibraryRepo).

use std::collections::BTreeMap;

use au_contracts::engine::SettingKey;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::provider::{SourceConfig, SourceKind, SyncCursor};
use au_contracts::rt::BoxFut;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::db::Db;
use crate::library::renew_source_tracks;

/// A source as it is stored.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredSource {
    pub config: SourceConfig,
    /// When its last scan was finished.
    pub last_sync_at: Option<UnixMs>,
    /// Songs it has now, without those that are missing.
    pub tracks: u32,
}

#[derive(Clone)]
pub struct SourceRepo {
    db: Db,
}

const SELECT: &str = "SELECT s.id, s.kind, s.name, s.enabled, s.priority, s.base_url, s.username, s.options_json, \
    s.last_sync_at, (SELECT count(DISTINCT v.track_id) FROM track_versions v \
      WHERE v.source_id = s.id AND v.missing_since IS NULL) FROM sources s";

impl SourceRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Sources for restoration and sync, oldest first, with one registration per managed plugin.
    pub fn list(&self) -> BoxFut<'static, Result<Vec<StoredSource>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(|conn| {
                let mut rows = conn
                    .prepare_cached(&format!("{SELECT} ORDER BY s.id"))?
                    .query_map([], read_source)?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                keep_plugin_registrations(&mut rows);
                Ok(rows)
            })
            .await
        })
    }

    pub fn get(&self, id: SourceId) -> BoxFut<'static, Result<StoredSource, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.prepare_cached(&format!("{SELECT} WHERE s.id = ?1"))?
                    .query_row([id.0], read_source)
                    .optional()
            })
            .await?
            .ok_or_else(not_found)
        })
    }

    /// Include deleted IDs when finding the next unused keychain slot.
    pub async fn last_allocated_id(&self) -> Result<SourceId, CoreError> {
        self.db
            .read(|conn| {
                conn.query_row(
                    "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='sources'),0)",
                    [],
                    |row| row.get(0).map(SourceId),
                )
            })
            .await
    }

    /// The engine serializes imports with source edits. Install the validated batch in
    /// one write transaction, always allocating fresh IDs and leaving sources disabled.
    pub async fn restore_preferences(
        &self,
        settings: &BTreeMap<SettingKey, serde_json::Value>,
        sources: Vec<SourceConfig>,
        now: UnixMs,
    ) -> Result<Vec<SourceConfig>, CoreError> {
        let mut rows = Vec::with_capacity(settings.len());
        for (key, value) in settings {
            key.check(value)
                .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "invalid preference"))?;
            rows.push((key.to_string(), value.to_string()));
        }
        let kinds = sources
            .iter()
            .map(|s| kind_text(s.kind))
            .collect::<Result<Vec<_>, _>>()?;
        self.db
            .write("settings.restore", move |tx| {
                let mut setting = tx.prepare_cached(
                    "INSERT INTO settings(key, value_json) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                )?;
                for row in rows {
                    setting.execute(row)?;
                }
                let mut insert = tx.prepare_cached(
                    "INSERT INTO sources(kind, name, base_url, username, enabled, priority, options_json, created_at, id)
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?8)",
                )?;
                let mut restored = sources;
                for (cfg, kind) in restored.iter_mut().zip(kinds) {
                    insert.execute(params![
                        kind,
                        cfg.name,
                        cfg.base_url,
                        cfg.username,
                        cfg.priority,
                        cfg.options.to_string(),
                        now,
                        cfg.id.0
                    ])?;
                    cfg.enabled = false;
                }
                Ok(restored)
            })
            .await
    }

    /// Adds a source and answers its id; the one in `config` does not count.
    pub fn add(&self, config: SourceConfig, now: UnixMs) -> BoxFut<'static, Result<SourceId, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let kind = kind_text(config.kind)?;
            let options = config.options.to_string();
            db.write("sources.add", move |tx| {
                // The plugin can reconnect on a new port. Check its stable id inside the
                // write transaction, even if two app instances both saw an empty list.
                if let Some(id) = plugin_id(&config)
                    && tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sources WHERE kind = ?1 AND json_extract(options_json, '$.plugin') = ?2)",
                        params![kind, id],
                        |row| row.get::<_, bool>(0),
                    )?
                {
                    return Ok(Err(CoreError::new(ErrorCode::Conflict, "plugin already has a source")));
                }
                tx.execute(
                    "INSERT INTO sources(kind, name, base_url, username, enabled, priority, options_json, created_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![
                        kind,
                        config.name,
                        config.base_url,
                        config.username,
                        config.enabled,
                        config.priority,
                        options,
                        now
                    ],
                )?;
                Ok(Ok(SourceId(tx.last_insert_rowid())))
            })
            .await?
        })
    }

    /// Changes name, address, user, options and priority. `kind` and `enabled` stay as they are. Another address, user
    /// or option means another library, so the next scan starts from the beginning.
    pub fn update(&self, config: SourceConfig) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("sources.update", move |tx| {
                let Some(old) = one(tx, config.id)? else {
                    return Ok(Err(not_found()));
                };
                let old = old.config;
                if plugin_id(&old) != plugin_id(&config) {
                    return Ok(Err(CoreError::new(
                        ErrorCode::InvalidInput,
                        "cannot change plugin identity",
                    )));
                }
                tx.execute(
                    "UPDATE sources SET name = ?2, base_url = ?3, username = ?4, options_json = ?5, priority = ?6 \
                     WHERE id = ?1",
                    params![
                        config.id.0,
                        config.name,
                        config.base_url,
                        config.username,
                        config.options.to_string(),
                        config.priority
                    ],
                )?;
                if (&old.base_url, &old.username, &old.options) != (&config.base_url, &config.username, &config.options)
                {
                    tx.execute("UPDATE sources SET sync_cursor = NULL WHERE id = ?1", [config.id.0])?;
                }
                if old.options.get("libraryIds") != config.options.get("libraryIds") {
                    // A portrait from a deselected library must not outlive its directory.
                    tx.execute(
                        "UPDATE artists SET cover_id=NULL WHERE cover_id IN (SELECT id FROM covers WHERE source_id=?1)",
                        [config.id.0],
                    )?;
                }
                if old.priority != config.priority {
                    renew_source_tracks(tx, config.id.0)?;
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Where the next scan goes on. `None`: from the beginning.
    pub fn cursor(&self, id: SourceId) -> BoxFut<'static, Result<Option<SyncCursor>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row("SELECT sync_cursor FROM sources WHERE id = ?1", [id.0], |row| {
                    Ok(row.get::<_, Option<String>>(0)?.map(SyncCursor))
                })
                .optional()
            })
            .await?
            .ok_or_else(not_found)
        })
    }

    /// A scan is finished. Without a `cursor` the next one starts where this one did.
    pub fn scanned(
        &self,
        id: SourceId,
        cursor: Option<SyncCursor>,
        at: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let changed = db
                .write("sources.scanned", move |tx| {
                    tx.execute(
                        "UPDATE sources SET sync_cursor = ifnull(?2, sync_cursor), last_sync_at = ?3 WHERE id = ?1",
                        params![id.0, cursor.as_ref().map(|cursor| &cursor.0), at],
                    )
                })
                .await?;
            if changed == 0 { Err(not_found()) } else { Ok(()) }
        })
    }
}

fn plugin_id(config: &SourceConfig) -> Option<&str> {
    if config.kind != SourceKind::HttpPlugin {
        return None;
    }
    config.options["plugin"].as_str().filter(|id| !id.is_empty())
}

/// Older databases can have several ports for one plugin. Keep the row with the most
/// music, then the latest scan, then the oldest id. Leave every library on disk intact.
fn keep_plugin_registrations(rows: &mut Vec<StoredSource>) {
    let mut best = BTreeMap::new();
    for row in rows.iter() {
        if let Some(id) = plugin_id(&row.config) {
            let rank = (row.tracks, row.last_sync_at, std::cmp::Reverse(row.config.id));
            let entry = best.entry(id.to_owned()).or_insert(rank);
            *entry = (*entry).max(rank);
        }
    }
    rows.retain(|row| plugin_id(&row.config).is_none_or(|id| best[id].2.0 == row.config.id));
}

fn one(conn: &Connection, id: SourceId) -> rusqlite::Result<Option<StoredSource>> {
    conn.query_row(&format!("{SELECT} WHERE s.id = ?1"), [id.0], read_source)
        .optional()
}

fn read_source(row: &Row<'_>) -> rusqlite::Result<StoredSource> {
    let kind: String = row.get(1)?;
    let options: String = row.get(7)?;
    Ok(StoredSource {
        config: SourceConfig {
            id: SourceId(row.get(0)?),
            kind: parse(1, &serde_json::Value::String(kind).to_string())?,
            name: row.get(2)?,
            enabled: row.get(3)?,
            priority: row.get(4)?,
            base_url: row.get(5)?,
            username: row.get(6)?,
            options: parse(7, &options)?,
        },
        last_sync_at: row.get(8)?,
        tracks: row.get(9)?,
    })
}

fn parse<T: serde::de::DeserializeOwned>(column: usize, json: &str) -> rusqlite::Result<T> {
    serde_json::from_str(json).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, rusqlite::types::Type::Text, Box::new(error))
    })
}

/// As the rest of the store writes it: `local`, `subsonic` and so on.
fn kind_text(kind: SourceKind) -> Result<String, CoreError> {
    match serde_json::to_value(kind) {
        Ok(serde_json::Value::String(text)) => Ok(text),
        _ => Err(CoreError::new(ErrorCode::InvalidInput, "unknown kind of source")),
    }
}

fn not_found() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "no such source")
}
