//! Saved lobby documents.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{HomeDoc, PresetSummary, SkinRef};
use au_contracts::ids::{PresetId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::SettingsRepo;

impl SettingsRepo {
    /// Every preset, with its skin and which one is active.
    pub fn presets(&self) -> BoxFut<'static, Result<Vec<PresetSummary>, CoreError>> {
        self.available_presets(None)
    }

    /// An unavailable built-in can return on the next launch. Leave its record and all user presets intact.
    pub fn available_presets(
        &self,
        installed: Option<&'static [String]>,
    ) -> BoxFut<'static, Result<Vec<PresetSummary>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt =
                    conn.prepare("SELECT id, name, doc_json, builtin, active FROM home_presets ORDER BY id")?;
                let rows = stmt.query_map([], |row| {
                    let builtin: Option<String> = row.get(3)?;
                    if let (Some(ids), Some(key)) = (installed, &builtin)
                        && !ids.contains(key)
                    {
                        return Ok(None);
                    }
                    let doc_json: String = row.get(2)?;
                    let skin = match serde_json::from_str::<HomeDoc>(&doc_json) {
                        Ok(doc) => doc.skin.id,
                        Err(_) => SkinRef::default().id,
                    };
                    Ok(Some(PresetSummary {
                        id: PresetId(row.get(0)?),
                        name: row.get(1)?,
                        builtin: builtin.is_some(),
                        active: row.get::<_, i64>(4)? != 0,
                        skin,
                    }))
                })?;
                let mut presets = Vec::new();
                for row in rows {
                    if let Some(preset) = row? {
                        presets.push(preset);
                    }
                }
                Ok(presets)
            })
            .await
        })
    }

    /// One preset's document.
    pub fn preset(&self, id: PresetId) -> BoxFut<'static, Result<HomeDoc, CoreError>> {
        let raw = self.preset_json(id);
        Box::pin(async move {
            serde_json::from_str::<HomeDoc>(&raw.await?)
                .map_err(|error| CoreError::new(ErrorCode::InvalidInput, error.to_string()))
        })
    }

    /// Whether any saved lobby contains this text.
    pub fn presets_mention(&self, text: String) -> BoxFut<'static, Result<bool, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT EXISTS (SELECT 1 FROM home_presets WHERE instr(doc_json, ?1) > 0)",
                    [text],
                    |row| row.get(0),
                )
            })
            .await
        })
    }

    /// Original bytes for tolerant reading and recovery, before any unknown fields can be lost.
    pub fn preset_json(&self, id: PresetId) -> BoxFut<'static, Result<String, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let text = db
                .read(move |conn| {
                    let text = conn
                        .query_row("SELECT doc_json FROM home_presets WHERE id = ?1", [id.0], |row| {
                            row.get::<_, String>(0)
                        })
                        .optional()?;
                    Ok(text)
                })
                .await?;
            let Some(text) = text else {
                let id = id.0;
                return Err(CoreError::new(
                    ErrorCode::NotFound,
                    format!("preset {id} does not exist"),
                ));
            };
            Ok(text)
        })
    }

    /// Give a new user copy its id and make it current in the same transaction.
    pub fn create_active_preset(&self, doc: HomeDoc, at: UnixMs) -> BoxFut<'static, Result<PresetId, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let text =
                serde_json::to_string(&doc).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            db.write("settings.create_active_preset", move |tx| {
                tx.execute("UPDATE home_presets SET active = 0 WHERE active <> 0", [])?;
                tx.execute(
                    "INSERT INTO home_presets(name, doc_json, active, updated_at) VALUES (?1, ?2, 1, ?3)",
                    params![doc.name, text, at],
                )?;
                Ok(PresetId(tx.last_insert_rowid()))
            })
            .await
        })
    }

    /// Saves a preset. `id` updates an existing one; `builtin` upserts by built-in id or marks a new one.
    pub fn save_preset(
        &self,
        id: Option<PresetId>,
        name: String,
        doc: HomeDoc,
        builtin: Option<String>,
        at: UnixMs,
    ) -> BoxFut<'static, Result<PresetId, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let doc_json =
                serde_json::to_string(&doc).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            db
                .write("settings.save_preset", move |tx| {
                    if let Some(preset_id) = id {
                        let exists: Option<i64> = tx
                            .query_row(
                                "SELECT 1 FROM home_presets WHERE id = ?1",
                                [preset_id.0],
                                |row| row.get(0),
                            )
                            .optional()?;
                        if exists.is_none() {
                            let id = preset_id.0;
                            return Ok(Err(CoreError::new(
                                ErrorCode::NotFound,
                                format!("preset {id} does not exist"),
                            )));
                        }
                        if let Some(builtin_id) = &builtin {
                            let clash: Option<i64> = tx
                                .query_row(
                                    "SELECT 1 FROM home_presets WHERE builtin = ?1 AND id <> ?2",
                                    params![builtin_id, preset_id.0],
                                    |row| row.get(0),
                                )
                                .optional()?;
                            if clash.is_some() {
                                return Ok(Err(CoreError::new(
                                    ErrorCode::Conflict,
                                    "another preset has this built-in id",
                                )));
                            }
                        }
                        tx.execute(
                            "UPDATE home_presets SET name = ?1, doc_json = ?2, builtin = COALESCE(?3, builtin), updated_at = ?4 WHERE id = ?5",
                            params![name, doc_json, builtin, at, preset_id.0],
                        )?;
                        return Ok(Ok(preset_id));
                    }
                    if let Some(builtin_id) = &builtin {
                        let existing: Option<i64> = tx
                            .query_row(
                                "SELECT id FROM home_presets WHERE builtin = ?1",
                                [builtin_id],
                                |row| row.get(0),
                            )
                            .optional()?;
                        if let Some(existing) = existing {
                            tx.execute(
                                "UPDATE home_presets SET name = ?1, doc_json = ?2, updated_at = ?3 WHERE id = ?4",
                                params![name, doc_json, at, existing],
                            )?;
                            return Ok(Ok(PresetId(existing)));
                        }
                    }
                    tx.execute(
                        "INSERT INTO home_presets(name, doc_json, builtin, active, updated_at) \
                         VALUES (?1, ?2, ?3, NOT EXISTS(SELECT 1 FROM home_presets WHERE active <> 0), ?4)",
                        params![name, doc_json, builtin, at],
                    )?;
                    Ok(Ok(PresetId(tx.last_insert_rowid())))
                })
                .await?
        })
    }

    /// Makes one preset the active one. Every other loses `active`.
    pub fn activate_preset(&self, id: PresetId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("settings.activate_preset", move |tx| {
                let exists: Option<i64> = tx
                    .query_row("SELECT 1 FROM home_presets WHERE id = ?1", [id.0], |row| row.get(0))
                    .optional()?;
                if exists.is_none() {
                    let id = id.0;
                    return Ok(Err(CoreError::new(
                        ErrorCode::NotFound,
                        format!("preset {id} does not exist"),
                    )));
                }
                tx.execute(
                    "UPDATE home_presets SET active = CASE WHEN id = ?1 THEN 1 ELSE 0 END",
                    [id.0],
                )?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Renames a preset.
    pub fn rename_preset(&self, id: PresetId, name: String) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("settings.rename_preset", move |tx| {
                let changed = tx.execute("UPDATE home_presets SET name = ?1 WHERE id = ?2", params![name, id.0])?;
                if changed == 0 {
                    let id = id.0;
                    return Ok(Err(CoreError::new(
                        ErrorCode::NotFound,
                        format!("preset {id} does not exist"),
                    )));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Deletes a preset. When it was the active one, the newest remaining one becomes active.
    pub fn delete_preset(&self, id: PresetId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("settings.delete_preset", move |tx| {
                let active: Option<i64> = tx
                    .query_row("SELECT active FROM home_presets WHERE id = ?1", [id.0], |row| {
                        row.get(0)
                    })
                    .optional()?;
                let Some(active) = active else {
                    let id = id.0;
                    return Ok(Err(CoreError::new(
                        ErrorCode::NotFound,
                        format!("preset {id} does not exist"),
                    )));
                };
                tx.execute("DELETE FROM home_presets WHERE id = ?1", [id.0])?;
                if active != 0 {
                    tx.execute(
                        "UPDATE home_presets SET active = 1 WHERE id = \
                             (SELECT id FROM home_presets ORDER BY updated_at DESC, id DESC LIMIT 1)",
                        [],
                    )?;
                }
                Ok(Ok(()))
            })
            .await?
        })
    }
}
