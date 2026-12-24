//! Settings, presets and profiles.

mod presets;
mod profiles;
mod widgets;

use std::collections::BTreeMap;

use au_contracts::engine::SettingKey;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use crate::db::Db;

pub use self::widgets::WidgetRecord;

/// Settings, presets, profiles and widgets.
#[derive(Clone)]
pub struct SettingsRepo {
    db: Db,
}

impl SettingsRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// One setting, always valid: missing, unreadable or invalid stored values read as the default.
    pub fn get(&self, key: SettingKey) -> BoxFut<'static, Result<Value, CoreError>> {
        Box::pin(async move {
            let name = key.to_string();
            let stored = self
                .db
                .read(move |conn| {
                    let text = conn
                        .query_row(
                            "SELECT value_json FROM settings WHERE key = ?1",
                            [name],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()?;
                    Ok(text)
                })
                .await?;
            Ok(read_setting(&key, stored.as_deref()))
        })
    }

    /// Saves one setting after checking it against its key's type and limits.
    pub fn set(&self, key: SettingKey, value: Value) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            key.check(&value)
                .map_err(|reason| CoreError::new(ErrorCode::InvalidInput, reason))?;
            let name = key.to_string();
            let text = serde_json::to_string(&value)
                .map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            self.db
                .write("settings.set", move |tx| {
                    tx.execute(
                        "INSERT INTO settings(key, value_json) VALUES (?1, ?2) \
                         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
                        params![name, text],
                    )?;
                    Ok(())
                })
                .await
        })
    }

    /// Every stored setting whose key this app knows. Unknown keys stay in the table and are not returned; a stored
    /// value that can no longer be read is returned as its default.
    pub fn all(&self) -> BoxFut<'static, Result<BTreeMap<SettingKey, Value>, CoreError>> {
        Box::pin(async move {
            let rows = self
                .db
                .read(|conn| {
                    let mut stmt = conn.prepare("SELECT key, value_json FROM settings ORDER BY key")?;
                    let rows = stmt.query_map([], |row| {
                        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                    })?;
                    let mut all = Vec::new();
                    for row in rows {
                        all.push(row?);
                    }
                    Ok(all)
                })
                .await?;
            let mut values = BTreeMap::new();
            for (name, stored) in rows {
                let Ok(key) = name.parse::<SettingKey>() else {
                    continue;
                };
                let value = read_text(&key, &stored);
                values.insert(key, value);
            }
            Ok(values)
        })
    }
}

fn read_setting(key: &SettingKey, stored: Option<&str>) -> Value {
    stored.map_or_else(|| key.default_value(), |text| read_text(key, text))
}

fn read_text(key: &SettingKey, text: &str) -> Value {
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return key.default_value();
    };
    if key.check(&value).is_err() {
        return key.default_value();
    }
    value
}
