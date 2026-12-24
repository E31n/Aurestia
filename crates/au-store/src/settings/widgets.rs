//! Installed widgets and the data their scripts keep.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{UnixMs, WidgetId};
use au_contracts::rt::BoxFut;
use au_contracts::widget::Permission;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use super::SettingsRepo;

/// One installed widget as the database keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetRecord {
    pub id: WidgetId,
    pub version: String,
    pub manifest: Value,
    pub path: String,
    pub grants: Vec<Permission>,
    pub installed_at: UnixMs,
}

impl SettingsRepo {
    /// Every installed widget, by id.
    pub fn widgets(&self) -> BoxFut<'static, Result<Vec<WidgetRecord>, CoreError>> {
        Box::pin(async move {
            let rows: Vec<(String, String, String, String, String, i64)> = self
                .db
                .read(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT id, version, manifest_json, path, grants_json, installed_at FROM widgets ORDER BY id",
                    )?;
                    let rows = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                            row.get::<_, String>(4)?,
                            row.get::<_, i64>(5)?,
                        ))
                    })?;
                    let mut all = Vec::new();
                    for row in rows {
                        all.push(row?);
                    }
                    Ok(all)
                })
                .await?;
            let mut widgets = Vec::with_capacity(rows.len());
            for (id, version, manifest_json, path, grants_json, installed_at) in rows {
                let manifest = serde_json::from_str::<Value>(&manifest_json)
                    .map_err(|error| CoreError::new(ErrorCode::Corrupt, error.to_string()))?;
                let grants = serde_json::from_str::<Vec<Permission>>(&grants_json)
                    .map_err(|error| CoreError::new(ErrorCode::Corrupt, error.to_string()))?;
                widgets.push(WidgetRecord {
                    id: WidgetId(id),
                    version,
                    manifest,
                    path,
                    grants,
                    installed_at,
                });
            }
            Ok(widgets)
        })
    }

    /// Saves or replaces the record of an installed widget.
    pub fn save_widget(&self, widget: WidgetRecord) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            let WidgetRecord {
                id,
                version,
                manifest,
                path,
                grants,
                installed_at,
            } = widget;
            let manifest_json = serde_json::to_string(&manifest)
                .map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            let grants_json = serde_json::to_string(&grants)
                .map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            self.db
                .write("settings.save_widget", move |tx| {
                    tx.execute(
                        "INSERT INTO widgets(id, version, manifest_json, path, grants_json, installed_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                         ON CONFLICT(id) DO UPDATE SET version = excluded.version, manifest_json = excluded.manifest_json, \
                         path = excluded.path, grants_json = excluded.grants_json, installed_at = excluded.installed_at",
                        params![id.0, version, manifest_json, path, grants_json, installed_at],
                    )?;
                    Ok(())
                })
                .await
        })
    }

    /// Removes a widget and the data it kept.
    pub fn remove_widget(&self, id: WidgetId) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("settings.remove_widget", move |tx| {
                    let changed = tx.execute("DELETE FROM widgets WHERE id = ?1", params![id.0])?;
                    if changed == 0 {
                        let id = id.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("widget {id} does not exist"),
                        )));
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// Replaces the grants of one installed widget.
    pub fn set_widget_grants(
        &self,
        id: WidgetId,
        grants: Vec<Permission>,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            let grants_json = serde_json::to_string(&grants)
                .map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            self.db
                .write("settings.set_widget_grants", move |tx| {
                    let changed = tx.execute(
                        "UPDATE widgets SET grants_json = ?1 WHERE id = ?2",
                        params![grants_json, id.0],
                    )?;
                    if changed == 0 {
                        let id = id.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("widget {id} does not exist"),
                        )));
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// One value a widget script kept.
    pub fn widget_kv_get(
        &self,
        id: WidgetId,
        key: String,
    ) -> BoxFut<'static, Result<Option<String>, CoreError>> {
        Box::pin(async move {
            self.db
                .read(move |conn| {
                    let value = conn
                        .query_row(
                            "SELECT value FROM widget_kv WHERE widget_id = ?1 AND key = ?2",
                            params![id.0, key],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()?;
                    Ok(value)
                })
                .await
        })
    }

    /// Keeps one value for a widget script.
    pub fn widget_kv_set(
        &self,
        id: WidgetId,
        key: String,
        value: String,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("settings.widget_kv_set", move |tx| {
                    let exists: Option<i64> = tx
                        .query_row(
                            "SELECT 1 FROM widgets WHERE id = ?1",
                            params![id.0],
                            |row| row.get(0),
                        )
                        .optional()?;
                    if exists.is_none() {
                        let id = id.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("widget {id} does not exist"),
                        )));
                    }
                    tx.execute(
                        "INSERT INTO widget_kv(widget_id, key, value) VALUES (?1, ?2, ?3) \
                         ON CONFLICT(widget_id, key) DO UPDATE SET value = excluded.value",
                        params![id.0, key, value],
                    )?;
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// Forgets one value of a widget script.
    pub fn widget_kv_remove(&self, id: WidgetId, key: String) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("settings.widget_kv_remove", move |tx| {
                    tx.execute(
                        "DELETE FROM widget_kv WHERE widget_id = ?1 AND key = ?2",
                        params![id.0, key],
                    )?;
                    Ok(())
                })
                .await
        })
    }
}
