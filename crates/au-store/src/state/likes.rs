//! How likes and ratings travel between the app and its servers.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::library::{Outgoing, StateField};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, ToSql, Transaction, params, params_from_iter};

use super::{CompareRow, StateKind, StateRepo, decode_state, encode_state, field_name, invalid, state_kind};
use crate::outbox::{OutboxRepo, decode_payload, encode_payload};

/// The outbox lane of likes and ratings. Each entry's payload is one [`Outgoing`].
pub const STATE_LANE: &str = "likes";

struct PreparedOutgoing {
    out: Outgoing,
    payload_json: String,
    dedupe_key: String,
}

impl StateRepo {
    /// Sort by when the listener tapped the heart, independent of play and import order.
    pub fn recent_likes(&self, limit: u32) -> BoxFut<'static, Result<Vec<(TrackId, UnixMs)>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT t.id, COALESCE(st.liked_at, t.added_at) FROM tracks t
                     JOIN track_state st ON st.track_id=t.id WHERE t.hidden=0 AND t.liked=1
                     ORDER BY st.liked_at DESC, t.added_at DESC, t.id DESC LIMIT ?1",
                )?;
                let rows = stmt.query_map([limit], |row| Ok((TrackId(row.get(0)?), row.get(1)?)))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .await
        })
    }

    /// Sets `field` on every track in `tracks` and queues `out`, in one transaction.
    pub fn set_state(
        &self,
        tracks: Vec<TrackId>,
        field: StateField,
        out: Vec<Outgoing>,
        at: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let kind = state_kind(field)?;
            let value = encode_state(field)?;
            let prepared = prepare_out(out, field)?;
            let targets: BTreeSet<TrackId> = tracks.into_iter().collect();
            db.write("state.set_state", move |tx| {
                let mut exists = tx.prepare("SELECT 1 FROM tracks WHERE id = ?1")?;
                for track in &targets {
                    if !exists.exists([track.0])? {
                        let id = track.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("track {id} does not exist"),
                        )));
                    }
                }
                drop(exists);
                for entry in &prepared {
                    let Some((track, source, item)) = version_row(tx, entry.out.version)? else {
                        return Ok(Err(conflict()));
                    };
                    if !targets.contains(&TrackId(track)) || source != entry.out.source.0 || item != entry.out.item {
                        return Ok(Err(conflict()));
                    }
                }
                for track in &targets {
                    apply_track_state(tx, *track, kind, value, at)?;
                }
                for entry in &prepared {
                    push(tx, entry, at)?;
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// The `version_state` rows of a source, for the items a scan has written, with the app's value and whether an
    /// entry waits.
    pub fn to_compare(
        &self,
        source: SourceId,
        items: Vec<String>,
    ) -> BoxFut<'static, Result<Vec<CompareRow>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db
                .read(move |conn| {
                    let mut waiting = BTreeSet::new();
                    {
                        let mut stmt = conn.prepare(
                            "SELECT dedupe_key FROM outbox WHERE lane = ?1 AND source_id = ?2",
                        )?;
                        let mut rows = stmt.query(params![STATE_LANE, source.0])?;
                        while let Some(row) = rows.next()? {
                            waiting.insert(row.get::<_, String>(0)?);
                        }
                    }
                    let mut result = Vec::new();
                    for chunk in items.chunks(400) {
                        let placeholders = vec!["?"; chunk.len()].join(",");
                        let sql = format!(
                            "SELECT vs.version_id, v.track_id, v.source_id, v.item, vs.field, vs.seen, vs.base, vs.base_at, \
                             COALESCE(ts.liked, 0), ts.rating \
                             FROM version_state vs JOIN track_versions v ON v.id = vs.version_id \
                             LEFT JOIN track_state ts ON ts.track_id = v.track_id \
                             WHERE v.source_id = ?1 AND vs.seen IS NOT NULL AND vs.field IN ('liked', 'rating') \
                             AND v.item IN ({placeholders}) ORDER BY v.item, vs.field, vs.version_id"
                        );
                        let mut stmt = conn.prepare(&sql)?;
                        let mut values: Vec<&dyn ToSql> = Vec::with_capacity(chunk.len() + 1);
                        values.push(&source.0);
                        for item in chunk {
                            values.push(item);
                        }
                        let mut rows = stmt.query(params_from_iter(values))?;
                        while let Some(row) = rows.next()? {
                            let version = VersionId(row.get(0)?);
                            let track = TrackId(row.get(1)?);
                            let row_source = SourceId(row.get(2)?);
                            let item: String = row.get(3)?;
                            let field: String = row.get(4)?;
                            let kind = if field == "liked" {
                                StateKind::Liked
                            } else {
                                StateKind::Rating
                            };
                            let seen: i64 = row.get(5)?;
                            let base: Option<i64> = row.get(6)?;
                            let base_at: Option<i64> = row.get(7)?;
                            let liked: i64 = row.get(8)?;
                            let rating: Option<i64> = row.get(9)?;
                            let app_value = if kind == StateKind::Liked {
                                liked
                            } else {
                                rating.unwrap_or(0)
                            };
                            let app = decode_state(kind, app_value);
                            let seen = decode_state(kind, seen);
                            let base = base.map(|value| decode_state(kind, value));
                            let waiting = waiting.contains(&dedupe_key(row_source, &item, kind));
                            result.push(CompareRow {
                                version,
                                track,
                                source: row_source,
                                item,
                                kind,
                                app,
                                seen,
                                base,
                                base_at,
                                waiting,
                            });
                        }
                    }
                    Ok(result)
                })
                .await
        })
    }

    /// Takes a server's value into the app and its base, and queues `out` for the other versions of the track.
    pub fn take(
        &self,
        version: VersionId,
        field: StateField,
        out: Vec<Outgoing>,
        at: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let kind = state_kind(field)?;
            let value = encode_state(field)?;
            let prepared = prepare_out(out, field)?;
            db
                .write("state.take", move |tx| {
                    let Some((track, _, _)) = version_row(tx, version)? else {
                        let id = version.0;
                        return Ok(Err(CoreError::new(
                            ErrorCode::NotFound,
                            format!("version {id} does not exist"),
                        )));
                    };
                    for entry in &prepared {
                        let Some((other_track, source, item)) = version_row(tx, entry.out.version)? else {
                            return Ok(Err(conflict()));
                        };
                        if other_track != track
                            || source != entry.out.source.0
                            || item != entry.out.item
                        {
                            return Ok(Err(conflict()));
                        }
                    }
                    tx.execute(
                        "INSERT INTO version_state(version_id, field, seen, base, base_at) VALUES (?1, ?2, ?3, ?3, ?4) \
                         ON CONFLICT(version_id, field) DO UPDATE SET seen = excluded.seen, base = excluded.base, base_at = excluded.base_at",
                        params![version.0, field_name(kind), value, at],
                    )?;
                    apply_track_state(tx, TrackId(track), kind, value, at)?;
                    for entry in &prepared {
                        if entry.out.version != version {
                            push(tx, entry, at)?;
                        }
                    }
                    Ok(Ok(()))
                })
                .await?
        })
    }

    /// Confirms an outbox entry. An answer to an older entry changes nothing.
    pub fn confirmed(
        &self,
        entry: i64,
        version: VersionId,
        field: StateField,
        at: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let kind = state_kind(field)?;
            let value = encode_state(field)?;
            db.write("state.confirmed", move |tx| {
                let payload = tx
                    .query_row(
                        "SELECT payload_json FROM outbox WHERE id = ?1 AND lane = ?2",
                        params![entry, STATE_LANE],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?;
                let Some(payload) = payload else {
                    return Ok(Ok(()));
                };
                let stored: Outgoing = match decode_payload(&payload) {
                    Ok(stored) => stored,
                    Err(error) => return Ok(Err(error)),
                };
                if stored.version != version || stored.field != field {
                    return Ok(Ok(()));
                }
                tx.execute(
                    "DELETE FROM outbox WHERE id = ?1 AND lane = ?2",
                    params![entry, STATE_LANE],
                )?;
                let track = tx
                    .query_row(
                        "SELECT track_id FROM track_versions WHERE id = ?1",
                        [version.0],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()?;
                let Some(track) = track else {
                    return Ok(Ok(()));
                };
                let app = track_value(tx, TrackId(track), kind)?;
                let base = (app == value).then_some(value);
                tx.execute(
                    "INSERT INTO version_state(version_id, field, base, base_at) VALUES (?1, ?2, ?3, ?4) \
                         ON CONFLICT(version_id, field) DO UPDATE SET base = excluded.base, base_at = excluded.base_at",
                    params![version.0, field_name(kind), base, at],
                )?;
                Ok(Ok(()))
            })
            .await?
        })
    }
}

fn prepare_out(out: Vec<Outgoing>, expected: StateField) -> Result<Vec<PreparedOutgoing>, CoreError> {
    let expected_kind = state_kind(expected)?;
    let mut prepared = Vec::with_capacity(out.len());
    for entry in out {
        if state_kind(entry.field)? != expected_kind || entry.field != expected {
            return Err(invalid("an outbox entry carries another value"));
        }
        let payload_json = encode_payload(&entry)?;
        let dedupe_key = dedupe_key(entry.source, &entry.item, expected_kind);
        prepared.push(PreparedOutgoing {
            out: entry,
            payload_json,
            dedupe_key,
        });
    }
    Ok(prepared)
}

fn dedupe_key(source: SourceId, item: &str, kind: StateKind) -> String {
    let source_id = source.0;
    let kind = field_name(kind);
    let len = item.len();
    format!("{source_id}:{kind}:{len}:{item}")
}

fn conflict() -> CoreError {
    CoreError::new(
        ErrorCode::Conflict,
        "a version in the outbox entries belongs to another song now",
    )
}

fn version_row(tx: &Transaction<'_>, version: VersionId) -> rusqlite::Result<Option<(i64, i64, String)>> {
    tx.query_row(
        "SELECT track_id, source_id, item FROM track_versions WHERE id = ?1",
        [version.0],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )
    .optional()
}

fn track_value(tx: &Transaction<'_>, track: TrackId, kind: StateKind) -> rusqlite::Result<i64> {
    let row = tx
        .query_row(
            "SELECT liked, rating FROM track_state WHERE track_id = ?1",
            [track.0],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)),
        )
        .optional()?;
    Ok(match row {
        None => 0,
        Some((liked, rating)) => match kind {
            StateKind::Liked => liked,
            StateKind::Rating => rating.unwrap_or(0),
        },
    })
}

fn apply_track_state(
    tx: &Transaction<'_>,
    track: TrackId,
    kind: StateKind,
    value: i64,
    at: UnixMs,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO track_state(track_id) VALUES (?1) ON CONFLICT(track_id) DO NOTHING",
        [track.0],
    )?;
    match kind {
        StateKind::Liked => {
            tx.execute(
                "UPDATE track_state SET liked = ?2, liked_at = CASE WHEN ?2 = 1 THEN COALESCE(liked_at, ?3) ELSE NULL END WHERE track_id = ?1",
                params![track.0, value, at],
            )?;
        }
        StateKind::Rating => {
            tx.execute(
                "UPDATE track_state SET rating = CASE WHEN ?2 = 0 THEN NULL ELSE ?2 END WHERE track_id = ?1",
                params![track.0, value],
            )?;
        }
    }
    Ok(())
}

fn push(tx: &Transaction<'_>, entry: &PreparedOutgoing, at: UnixMs) -> rusqlite::Result<()> {
    let source = Some(entry.out.source);
    OutboxRepo::push_in(tx, STATE_LANE, Some(&entry.dedupe_key), source, &entry.payload_json, at)?;
    Ok(())
}
