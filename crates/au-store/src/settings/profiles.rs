//! Equaliser and device profiles.

use au_contracts::audio::{EqCurve, GainMode};
use au_contracts::engine::{DeviceProfile, EqOrigin, EqProfile, Quality};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{EqProfileId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use super::SettingsRepo;

impl SettingsRepo {
    /// Every EQ profile.
    pub fn eq_profiles(&self) -> BoxFut<'static, Result<Vec<EqProfile>, CoreError>> {
        Box::pin(async move {
            let rows: Vec<(i64, String, String, String)> = self
                .db
                .read(|conn| {
                    let mut stmt =
                        conn.prepare("SELECT id, name, origin, curve_json FROM eq_profiles ORDER BY id")?;
                    let rows = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, i64>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, String>(2)?,
                            row.get::<_, String>(3)?,
                        ))
                    })?;
                    let mut all = Vec::new();
                    for row in rows {
                        all.push(row?);
                    }
                    Ok(all)
                })
                .await?;
            let mut profiles = Vec::with_capacity(rows.len());
            for (id, name, origin, curve_json) in rows {
                let origin = decode_eq_origin(&origin).ok_or_else(|| {
                    CoreError::new(ErrorCode::Corrupt, format!("eq profile {id} has an unknown origin"))
                })?;
                let curve = serde_json::from_str::<EqCurve>(&curve_json)
                    .map_err(|error| CoreError::new(ErrorCode::Corrupt, error.to_string()))?;
                profiles.push(EqProfile {
                    id: EqProfileId(id),
                    name,
                    origin,
                    curve,
                });
            }
            Ok(profiles)
        })
    }

    /// Saves an EQ profile. `id: None` inserts; `Some` updates.
    pub fn save_eq_profile(
        &self,
        id: Option<EqProfileId>,
        name: String,
        origin: EqOrigin,
        curve: EqCurve,
    ) -> BoxFut<'static, Result<EqProfileId, CoreError>> {
        Box::pin(async move {
            let origin_text = encode_eq_origin(origin);
            let curve_json = serde_json::to_string(&curve)
                .map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
            let id_value = id.map(|profile| profile.0);
            self.db
                .write("settings.save_eq_profile", move |tx| {
                    let clash: Option<i64> = tx
                        .query_row(
                            "SELECT 1 FROM eq_profiles WHERE name = ?1 AND id <> ?2",
                            params![name, id_value.unwrap_or(0)],
                            |row| row.get(0),
                        )
                        .optional()?;
                    if clash.is_some() {
                        return Ok(Err(CoreError::new(
                            ErrorCode::Conflict,
                            "another EQ profile has this name",
                        )));
                    }
                    if let Some(profile_id) = id_value {
                        let changed = tx.execute(
                            "UPDATE eq_profiles SET name = ?1, origin = ?2, curve_json = ?3 WHERE id = ?4",
                            params![name, origin_text, curve_json, profile_id],
                        )?;
                        if changed == 0 {
                            return Ok(Err(CoreError::new(
                                ErrorCode::NotFound,
                                format!("eq profile {profile_id} does not exist"),
                            )));
                        }
                        Ok(Ok(EqProfileId(profile_id)))
                    } else {
                        tx.execute(
                            "INSERT INTO eq_profiles(name, origin, curve_json) VALUES (?1, ?2, ?3)",
                            params![name, origin_text, curve_json],
                        )?;
                        Ok(Ok(EqProfileId(tx.last_insert_rowid())))
                    }
                })
                .await?
        })
    }

    /// Deletes an EQ profile. Device profiles that used it keep their other settings.
    pub fn delete_eq_profile(&self, id: EqProfileId) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("settings.delete_eq_profile", move |tx| {
                    let changed = tx.execute("DELETE FROM eq_profiles WHERE id = ?1", [id.0])?;
                    if changed == 0 {
                        let id = id.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("eq profile {id} does not exist"),
                        )));
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// Every remembered device profile.
    pub fn device_profiles(&self) -> BoxFut<'static, Result<Vec<DeviceProfile>, CoreError>> {
        Box::pin(async move {
            self.db
                .read(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT device_key, name, eq_profile_id, gain_mode, quality, volume FROM device_profiles ORDER BY device_key",
                    )?;
                    let rows = stmt.query_map([], |row| {
                        let gain_mode: Option<String> = row.get(3)?;
                        let quality: Option<String> = row.get(4)?;
                        Ok(DeviceProfile {
                            device: row.get(0)?,
                            name: row.get(1)?,
                            eq: row.get::<_, Option<i64>>(2)?.map(EqProfileId),
                            gain_mode: gain_mode.as_deref().and_then(decode_gain_mode),
                            quality: quality.as_deref().and_then(decode_quality),
                            volume: row.get(5)?,
                        })
                    })?;
                    let mut devices = Vec::new();
                    for row in rows {
                        devices.push(row?);
                    }
                    Ok(devices)
                })
                .await
        })
    }

    /// Remembers what one output should sound like.
    pub fn save_device_profile(
        &self,
        profile: DeviceProfile,
        at: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            let DeviceProfile {
                device,
                name,
                eq,
                gain_mode,
                quality,
                volume,
            } = profile;
            if volume.is_some_and(|volume| !volume.is_finite()) {
                return Err(CoreError::new(
                    ErrorCode::InvalidInput,
                    "the volume must be a finite number",
                ));
            }
            let gain_mode = gain_mode.map(encode_gain_mode).transpose()?;
            let quality = quality.map(encode_quality).transpose()?;
            self.db
                .write("settings.save_device_profile", move |tx| {
                    if let Some(profile_id) = eq {
                        let exists: Option<i64> = tx
                            .query_row(
                                "SELECT 1 FROM eq_profiles WHERE id = ?1",
                                [profile_id.0],
                                |row| row.get(0),
                            )
                            .optional()?;
                        if exists.is_none() {
                            let id = profile_id.0;
                            return Ok(Err(CoreError::new(
                                ErrorCode::NotFound,
                                format!("eq profile {id} does not exist"),
                            )));
                        }
                    }
                    tx.execute(
                        "INSERT INTO device_profiles(device_key, name, eq_profile_id, gain_mode, quality, volume, updated_at) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) \
                         ON CONFLICT(device_key) DO UPDATE SET name = excluded.name, eq_profile_id = excluded.eq_profile_id, \
                         gain_mode = excluded.gain_mode, quality = excluded.quality, volume = excluded.volume, updated_at = excluded.updated_at",
                        params![
                            device,
                            name,
                            eq.map(|profile| profile.0),
                            gain_mode,
                            quality,
                            volume,
                            at
                        ],
                    )?;
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// Forgets one output's profile.
    pub fn delete_device_profile(&self, device: String) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin(async move {
            self.db
                .write("settings.delete_device_profile", move |tx| {
                    let changed = tx.execute("DELETE FROM device_profiles WHERE device_key = ?1", [device])?;
                    if changed == 0 {
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            "that device profile does not exist",
                        )));
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }
}

fn encode_eq_origin(origin: EqOrigin) -> String {
    match origin {
        EqOrigin::Builtin => "builtin".to_owned(),
        EqOrigin::Headphones => "headphones".to_owned(),
        EqOrigin::Imported => "imported".to_owned(),
        EqOrigin::User => "user".to_owned(),
        _ => match serialize_enum(origin) {
            Ok(text) => text,
            Err(_) => "user".to_owned(),
        },
    }
}

fn decode_eq_origin(text: &str) -> Option<EqOrigin> {
    match text {
        "builtin" => Some(EqOrigin::Builtin),
        "headphones" => Some(EqOrigin::Headphones),
        "imported" => Some(EqOrigin::Imported),
        "user" => Some(EqOrigin::User),
        _ => serde_json::from_value(Value::String(text.to_owned())).ok(),
    }
}

fn encode_gain_mode(mode: GainMode) -> Result<String, CoreError> {
    match mode {
        GainMode::Off => Ok("off".to_owned()),
        GainMode::Track => Ok("track".to_owned()),
        GainMode::Album => Ok("album".to_owned()),
        GainMode::Auto => Ok("auto".to_owned()),
        _ => serialize_enum(mode),
    }
}

fn decode_gain_mode(text: &str) -> Option<GainMode> {
    match text {
        "off" => Some(GainMode::Off),
        "track" => Some(GainMode::Track),
        "album" => Some(GainMode::Album),
        "auto" => Some(GainMode::Auto),
        _ => serde_json::from_value(Value::String(text.to_owned())).ok(),
    }
}

fn encode_quality(quality: Quality) -> Result<String, CoreError> {
    match quality {
        Quality::Original => Ok("original".to_owned()),
        Quality::Kbps320 => Ok("kbps320".to_owned()),
        Quality::Kbps256 => Ok("kbps256".to_owned()),
        Quality::Kbps192 => Ok("kbps192".to_owned()),
        Quality::Kbps128 => Ok("kbps128".to_owned()),
        Quality::Kbps96 => Ok("kbps96".to_owned()),
        _ => serialize_enum(quality),
    }
}

fn decode_quality(text: &str) -> Option<Quality> {
    match text {
        "original" => Some(Quality::Original),
        "kbps320" => Some(Quality::Kbps320),
        "kbps256" => Some(Quality::Kbps256),
        "kbps192" => Some(Quality::Kbps192),
        "kbps128" => Some(Quality::Kbps128),
        "kbps96" => Some(Quality::Kbps96),
        _ => serde_json::from_value(Value::String(text.to_owned())).ok(),
    }
}

fn serialize_enum<T: serde::Serialize>(value: T) -> Result<String, CoreError> {
    match serde_json::to_value(value) {
        Ok(Value::String(text)) => Ok(text),
        Ok(other) => Ok(other.to_string()),
        Err(error) => Err(CoreError::new(ErrorCode::Internal, error.to_string())),
    }
}
