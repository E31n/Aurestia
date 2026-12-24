//! Moving versions between songs and joining two songs without losing what the user did.

use std::cmp::Reverse;

use rusqlite::{OptionalExtension, Transaction, params};

use super::renew::{audio_format, renew};

pub(super) fn move_version(tx: &Transaction<'_>, version_id: i64, to_track: i64) -> rusqlite::Result<()> {
    tx.prepare_cached(
        "UPDATE track_versions SET track_id = ?1, \
         joined = (SELECT ifnull(max(joined), 0) + 1 FROM track_versions WHERE track_id = ?1 AND id IS NOT ?2) \
         WHERE id = ?2",
    )?
    .execute(params![to_track, version_id])?;
    renew(tx, to_track)?;
    tx.prepare_cached("UPDATE version_state SET base = NULL WHERE version_id = ?1")?
        .execute([version_id])?;
    Ok(())
}

/// Copies the song a file is leaving, for a place that needs its own song.
pub(super) fn copy_track(tx: &Transaction<'_>, from: i64) -> rusqlite::Result<i64> {
    tx.prepare_cached(
        "INSERT INTO tracks(title, sort_title, duration_ms, mbid, match_key, added_at) \
         SELECT title, sort_title, duration_ms, mbid, match_key, added_at FROM tracks WHERE id = ?1",
    )?
    .execute([from])?;
    Ok(tx.last_insert_rowid())
}

/// Whether two songs carry texts of the user in the same language that differ.
pub(super) fn differ(tx: &Transaction<'_>, a: i64, b: i64) -> rusqlite::Result<bool> {
    let found: Option<i64> = tx
        .prepare_cached(
            "SELECT 1 FROM lyrics a JOIN lyrics b ON b.lang = a.lang AND b.origin = a.origin AND b.body <> a.body \
             WHERE a.origin = 'user' AND a.track_id = ?1 AND b.track_id = ?2",
        )?
        .query_row(params![a, b], |row| row.get(0))
        .optional()?;
    Ok(found.is_some())
}

const MOVES: [&str; 5] = [
    "UPDATE track_versions SET track_id = ?1 WHERE track_id = ?2",
    "UPDATE plays SET track_id = ?1 WHERE track_id = ?2",
    "UPDATE bookmarks SET track_id = ?1 WHERE track_id = ?2",
    "UPDATE playlist_items SET track_id = ?1 WHERE track_id = ?2",
    "UPDATE queue_items SET track_id = ?1 WHERE track_id = ?2",
];

#[derive(Clone, Copy)]
struct WaitingRank {
    disabled: u8,
    missing: u8,
    class: u8,
    rank: Reverse<u32>,
    priority: Reverse<i64>,
    id: i64,
}

/// Finished downloads stay; of several waiting ones only the best version's goes on.
fn prune_waiting_downloads(tx: &Transaction<'_>, keep: i64) -> rusqlite::Result<()> {
    let mut waiting: Vec<(WaitingRank, i64)> = {
        let mut stmt = tx.prepare_cached(
            "SELECT d.version_id, v.missing_since IS NOT NULL, s.kind, s.enabled, v.codec, v.sample_rate_hz, \
             v.bit_depth, v.channels, v.bitrate_kbps, s.priority, v.id \
             FROM downloads d JOIN track_versions v ON v.id = d.version_id JOIN sources s ON s.id = v.source_id \
             WHERE v.track_id = ?1 AND d.state <> 'done'",
        )?;
        let rows = stmt.query_map([keep], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, bool>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, Option<i64>>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, i64>(10)?,
            ))
        })?;
        let mut collected = Vec::new();
        for row in rows {
            let (version_id, missing, kind, enabled, codec, sample, depth, channels, bitrate, priority, id) = row?;
            let format = audio_format(&codec, sample, depth, channels, bitrate);
            let class = if !missing && kind == "local" { 0 } else if !missing { 1 } else { 2 };
            let key = WaitingRank {
                disabled: u8::from(!enabled),
                missing: u8::from(missing),
                class,
                rank: Reverse(format.rank()),
                priority: Reverse(priority),
                id,
            };
            collected.push((key, version_id));
        }
        collected
    };
    if waiting.len() <= 1 {
        return Ok(());
    }
    waiting.sort_by_key(|(key, _)| {
        (
            key.disabled,
            key.missing,
            key.class,
            key.rank,
            key.priority,
            key.id,
        )
    });
    let keep_version = waiting[0].1;
    let mut delete = tx.prepare_cached("DELETE FROM downloads WHERE version_id = ?1")?;
    for (_, version_id) in waiting.into_iter().skip(1) {
        if version_id != keep_version {
            delete.execute([version_id])?;
        }
    }
    Ok(())
}

/// Joins what the user did with both songs into `keep`. False when a user-written text would be lost.
pub(super) fn unite(tx: &Transaction<'_>, keep: i64, gone: i64) -> rusqlite::Result<bool> {
    if keep == gone || differ(tx, keep, gone)? {
        return Ok(false);
    }
    let old_pin: Option<String> = tx
        .prepare_cached("SELECT pin FROM tracks WHERE id = ?1")?
        .query_row([gone], |row| row.get::<_, Option<String>>(0))
        .optional()?
        .flatten();
    let keep_pin: Option<String> = tx
        .prepare_cached("SELECT pin FROM tracks WHERE id = ?1")?
        .query_row([keep], |row| row.get::<_, Option<String>>(0))
        .optional()?
        .flatten();
    if let Some(old) = old_pin {
        let pin = keep_pin.unwrap_or_else(|| old.clone());
        tx.prepare_cached("UPDATE tracks SET pin = NULL WHERE id = ?1")?
            .execute([gone])?;
        tx.prepare_cached("UPDATE tracks SET pin = ?1 WHERE id = ?2")?
            .execute(params![pin, keep])?;
        tx.prepare_cached("UPDATE track_pins SET pin = ?1 WHERE pin = ?2")?
            .execute(params![pin, old])?;
    }
    let offset: i64 = tx
        .prepare_cached("SELECT ifnull(max(joined), 0) FROM track_versions WHERE track_id = ?1")?
        .query_row([keep], |row| row.get(0))?;
    tx.prepare_cached("UPDATE track_versions SET joined = joined + ?1 WHERE track_id = ?2")?
        .execute(params![offset, gone])?;
    for sql in MOVES {
        tx.prepare_cached(sql)?.execute(params![keep, gone])?;
    }
    tx.prepare_cached(
        "UPDATE OR IGNORE lyrics SET track_id = ?1 WHERE track_id = ?2 AND origin = 'user'",
    )?
    .execute(params![keep, gone])?;
    tx.prepare_cached(
        "INSERT INTO track_state(track_id, liked, liked_at, rating, play_count, skip_count, last_played_at) \
         SELECT ?1, liked, liked_at, rating, play_count, skip_count, last_played_at FROM track_state WHERE track_id = ?2 \
         ON CONFLICT(track_id) DO UPDATE SET liked = max(liked, excluded.liked), \
         liked_at = ifnull(liked_at, excluded.liked_at), rating = ifnull(rating, excluded.rating), \
         play_count = play_count + excluded.play_count, skip_count = skip_count + excluded.skip_count, \
         last_played_at = nullif(max(ifnull(last_played_at, 0), ifnull(excluded.last_played_at, 0)), 0)",
    )?
    .execute(params![keep, gone])?;
    tx.prepare_cached(
        "UPDATE tracks SET (trim_start_ms, trim_end_ms) = (SELECT trim_start_ms, trim_end_ms FROM tracks WHERE id = ?2) \
         WHERE id = ?1 AND trim_start_ms = 0 AND trim_end_ms IS NULL",
    )?
    .execute(params![keep, gone])?;
    tx.prepare_cached("DELETE FROM tracks WHERE id = ?1")?
        .execute([gone])?;
    prune_waiting_downloads(tx, keep)?;
    renew(tx, keep)?;
    Ok(true)
}
