//! Changes that still have to reach a server.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::db::Db;

/// The delay stops growing here: after the first failures an entry waits 6 hours at most.
pub const RETRY_MAX_DELAY_MS: u64 = 6 * 60 * 60 * 1000;
/// An entry that would still wait this long after it was made is dropped with a notice.
pub const DROP_AFTER_MS: UnixMs = 30 * 24 * 60 * 60 * 1000;
/// Version written beside the payload of entries pushed through this repository.
pub const PAYLOAD_VERSION: u32 = 1;

/// How long to wait before trying an entry again after `failures` failed attempts:
/// 5 s, 30 s, 5 min, 1 h, then every 6 h.
pub fn retry_delay_ms(failures: u32) -> u64 {
    match failures {
        0 | 1 => 5_000,
        2 => 30_000,
        3 => 300_000,
        4 => 3_600_000,
        _ => RETRY_MAX_DELAY_MS,
    }
}

/// When an entry may be tried again after `failures` failed attempts at `now`.
pub fn retry_at(now: UnixMs, failures: u32) -> UnixMs {
    let delay = i64::try_from(retry_delay_ms(failures)).unwrap_or(i64::MAX);
    now.saturating_add(delay)
}

/// The versioned envelope that [`OutboxRepo::push`] writes around a lane's typed payload enum.
/// Entries written outside this repository (the likes of LIB-04, one `Outgoing` each) have no envelope and are
/// read as they are.
#[derive(Clone, Debug, PartialEq)]
pub enum OutboxPayload {
    /// Version 1.
    V1(serde_json::Value),
    /// A version written by a newer app; kept so that it is not mistaken for a raw payload.
    Newer { version: u32, payload: serde_json::Value },
}

#[derive(Serialize)]
struct EnvelopeRef<'a> {
    version: u32,
    payload: &'a serde_json::Value,
}

#[derive(Deserialize)]
struct Envelope {
    version: u32,
    payload: serde_json::Value,
}

impl Serialize for OutboxPayload {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Self::V1(payload) => EnvelopeRef {
                version: PAYLOAD_VERSION,
                payload,
            }
            .serialize(serializer),
            Self::Newer { version, payload } => EnvelopeRef {
                version: *version,
                payload,
            }
            .serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for OutboxPayload {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let envelope = Envelope::deserialize(deserializer)?;
        if envelope.version == PAYLOAD_VERSION {
            Ok(Self::V1(envelope.payload))
        } else {
            Ok(Self::Newer {
                version: envelope.version,
                payload: envelope.payload,
            })
        }
    }
}

/// Serialises a lane's typed payload enum with the payload version beside it.
pub fn encode_payload<T: Serialize>(payload: &T) -> Result<String, CoreError> {
    let value = serde_json::to_value(payload).map_err(internal)?;
    serde_json::to_string(&OutboxPayload::V1(value)).map_err(internal)
}

fn internal(error: serde_json::Error) -> CoreError {
    CoreError::new(ErrorCode::Internal, error.to_string())
}

fn bad_payload(error: serde_json::Error) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, format!("outbox payload cannot be read: {error}"))
}

/// One waiting outbox entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEntry {
    pub id: i64,
    pub lane: String,
    pub source: Option<SourceId>,
    pub dedupe_key: Option<String>,
    /// JSON text as stored. Normally a versioned [`OutboxPayload`] around the lane's enum.
    pub payload_json: String,
    pub attempts: u32,
    pub next_attempt_at: UnixMs,
    pub created_at: UnixMs,
}

impl OutboxEntry {
    /// Reads the lane's typed payload. Entries written by LIB-04 keep their payload without a version envelope;
    /// they are read as they are. An answer to an entry of a newer version of the app is `Corrupt` here.
    pub fn payload<T: DeserializeOwned>(&self) -> Result<T, CoreError> {
        let value: serde_json::Value =
            serde_json::from_str(&self.payload_json).map_err(bad_payload)?;
        let versioned = value.get("version").is_some() && value.get("payload").is_some();
        if versioned {
            let envelope: OutboxPayload = serde_json::from_value(value).map_err(bad_payload)?;
            let OutboxPayload::V1(payload) = envelope else {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    "the outbox payload was written by a newer version of the app",
                ));
            };
            serde_json::from_value(payload).map_err(bad_payload)
        } else {
            serde_json::from_value(value).map_err(bad_payload)
        }
    }
}

/// What became of a failed outbox entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FailOutcome {
    /// The entry waits for its next attempt.
    Waiting { attempts: u32, retry_at: UnixMs },
    /// The entry waited for 30 days and was dropped. The caller turns this record into a user notice.
    Dropped(OutboxNotice),
    /// No entry had that id: it was replaced by a newer change or was already handled.
    Gone,
}

/// A dropped entry, kept for the user to be told about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxNotice {
    pub id: i64,
    pub lane: String,
    pub source: Option<SourceId>,
    pub dedupe_key: Option<String>,
    pub payload_json: String,
    pub attempts: u32,
    pub dropped_at: UnixMs,
}

struct StoredEntry {
    lane: String,
    source: Option<SourceId>,
    dedupe_key: Option<String>,
    payload_json: String,
    attempts: u32,
    created_at: UnixMs,
}

/// Reads and writes the outbox.
#[derive(Clone)]
pub struct OutboxRepo {
    db: Db,
}

impl OutboxRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Adds an entry. An entry of the same lane with the same key is replaced by a **new row with a new id**, so a
    /// late answer to the old one does nothing. `payload` should be a typed enum; it is stored with a version.
    pub fn push<T: Serialize>(
        &self,
        lane: &str,
        dedupe_key: Option<&str>,
        source: Option<SourceId>,
        payload: &T,
        now: UnixMs,
    ) -> BoxFut<'static, Result<i64, CoreError>> {
        let db = self.db.clone();
        let lane = lane.to_owned();
        let dedupe_key = dedupe_key.map(str::to_owned);
        let payload_json = match encode_payload(payload) {
            Ok(payload_json) => payload_json,
            Err(error) => return Box::pin(async move { Err::<i64, CoreError>(error) }),
        };
        Box::pin(async move {
            db.write::<Result<i64, CoreError>>("outbox.push", move |tx| {
                let exists: bool = match source {
                    Some(source) => tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM sources WHERE id = ?1)",
                        [source.0],
                        |row| row.get(0),
                    )?,
                    None => true,
                };
                if !exists {
                    return Ok(Err(CoreError::new(ErrorCode::NotFound, "no such source")));
                }
                let id = push_in(tx, lane.as_str(), dedupe_key.as_deref(), source, &payload_json, now)?;
                Ok(Ok(id))
            })
            .await?
        })
    }

    /// Adds or replaces an entry inside a transaction the caller already opened, so that a change and its entry are
    /// saved together. `payload_json` comes from [`encode_payload`].
    pub fn push_in(
        tx: &Transaction<'_>,
        lane: &str,
        dedupe_key: Option<&str>,
        source: Option<SourceId>,
        payload_json: &str,
        now: UnixMs,
    ) -> rusqlite::Result<i64> {
        if let Some(key) = dedupe_key {
            tx.execute(
                "DELETE FROM outbox WHERE lane = ?1 AND dedupe_key = ?2",
                params![lane, key],
            )?;
        }
        tx.execute(
            "INSERT INTO outbox(lane, source_id, dedupe_key, payload_json, attempts, next_attempt_at, created_at) \
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?5)",
            params![lane, source.map(|source| source.0), dedupe_key, payload_json, now],
        )?;
        Ok(tx.last_insert_rowid())
    }

    /// Entries of one lane whose next attempt is due at `now`, oldest first. Reading does not remove them, so an
    /// entry is sent again after a restart between sending and the answer.
    pub fn due(
        &self,
        lane: &str,
        now: UnixMs,
        limit: u32,
    ) -> BoxFut<'static, Result<Vec<OutboxEntry>, CoreError>> {
        let db = self.db.clone();
        let lane = lane.to_owned();
        Box::pin(async move {
            db.read(move |conn| {
                let limit = i64::from(limit);
                let mut stmt = conn.prepare(
                    "SELECT id, lane, source_id, dedupe_key, payload_json, attempts, next_attempt_at, created_at \
                     FROM outbox WHERE lane = ?1 AND next_attempt_at <= ?2 ORDER BY id LIMIT ?3",
                )?;
                let rows = stmt.query_map(params![lane, now, limit], |row| {
                    let source: Option<i64> = row.get(2)?;
                    let attempts: i64 = row.get(5)?;
                    Ok(OutboxEntry {
                        id: row.get(0)?,
                        lane: row.get(1)?,
                        source: source.map(SourceId),
                        dedupe_key: row.get(3)?,
                        payload_json: row.get(4)?,
                        attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
                        next_attempt_at: row.get(6)?,
                        created_at: row.get(7)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
        })
    }

    /// Removes an entry the server accepted. An answer to an entry that was replaced or is already gone changes
    /// nothing.
    pub fn succeed(&self, id: i64) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<()>("outbox.succeed", move |tx| {
                tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
                Ok(())
            })
            .await
        })
    }

    /// Records a failed attempt. The entry waits until `retry_at`, unless that would be 30 days after it was made;
    /// then it is dropped and returned as a notice. An answer to an entry that is gone changes nothing.
    pub fn fail(&self, id: i64, retry_at: UnixMs) -> BoxFut<'static, Result<FailOutcome, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<FailOutcome, CoreError>>("outbox.fail", move |tx| {
                let row = tx
                    .query_row(
                        "SELECT lane, source_id, dedupe_key, payload_json, attempts, created_at \
                         FROM outbox WHERE id = ?1",
                        [id],
                        |row| {
                            let source: Option<i64> = row.get(1)?;
                            let attempts: i64 = row.get(4)?;
                            Ok(StoredEntry {
                                lane: row.get(0)?,
                                source: source.map(SourceId),
                                dedupe_key: row.get(2)?,
                                payload_json: row.get(3)?,
                                attempts: u32::try_from(attempts).unwrap_or(u32::MAX),
                                created_at: row.get(5)?,
                            })
                        },
                    )
                    .optional()?;
                let Some(entry) = row else {
                    return Ok(Ok(FailOutcome::Gone));
                };
                let attempts = entry.attempts.saturating_add(1);
                if retry_at >= entry.created_at.saturating_add(DROP_AFTER_MS) {
                    tx.execute("DELETE FROM outbox WHERE id = ?1", [id])?;
                    tracing::warn!(lane = %entry.lane, "dropped an outbox entry after 30 days");
                    return Ok(Ok(FailOutcome::Dropped(OutboxNotice {
                        id,
                        lane: entry.lane,
                        source: entry.source,
                        dedupe_key: entry.dedupe_key,
                        payload_json: entry.payload_json,
                        attempts,
                        dropped_at: retry_at,
                    })));
                }
                tx.execute(
                    "UPDATE outbox SET attempts = ?1, next_attempt_at = ?2 WHERE id = ?3",
                    params![i64::from(attempts), retry_at, id],
                )?;
                Ok(Ok(FailOutcome::Waiting { attempts, retry_at }))
            })
            .await?
        })
    }
}
