//! Scans, expiries, switching sources, and joining or splitting songs by hand.

use std::collections::{HashMap, HashSet};

use au_contracts::ids::{TrackId, VersionId};
use au_contracts::library::UpsertStats;
use rusqlite::{OptionalExtension, ToSql, Transaction, params, params_from_iter};

use super::choose::{ChooseInput, ChooseSql, choose};
use super::not_found;
use super::renew::{parse_meta, renew, tidy};
use super::stored::load;
use super::twice::twice;
use super::unite::{copy_track, move_version, unite};

/// Shows the songs of a source anew, after it was switched or its priority changed.
pub(crate) fn renew_source_tracks(tx: &Transaction<'_>, source_id: i64) -> rusqlite::Result<()> {
    let tracks: Vec<i64> = {
        let mut stmt = tx.prepare_cached("SELECT DISTINCT track_id FROM track_versions WHERE source_id = ?1")?;
        stmt.query_map([source_id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for track in tracks {
        renew(tx, track)?;
    }
    Ok(())
}

pub(super) fn learn_length(tx: &Transaction<'_>, version_id: i64, duration_ms: u32) -> rusqlite::Result<bool> {
    let track: Option<i64> = tx
        .prepare_cached(
            "UPDATE track_versions SET duration_ms = ?1 WHERE id = ?2 AND duration_ms = 0 RETURNING track_id",
        )?
        .query_row(params![duration_ms, version_id], |row| row.get(0))
        .optional()?;
    if let Some(track) = track {
        renew(tx, track)?;
    }
    Ok(track.is_some())
}

fn tidy_tracks(tx: &Transaction<'_>, tracks: &[i64]) -> rusqlite::Result<()> {
    for track in tracks {
        tidy(tx, *track)?;
    }
    Ok(())
}

pub(super) fn missing(tx: &Transaction<'_>, source_id: i64, items: &[String], began_at: i64) -> rusqlite::Result<()> {
    // A settings change clears the cursor. Reconcile only once a complete listing
    // has succeeded. A later ordinary scan still gets the usual missing-file grace.
    let scope: Option<bool> = tx
        .query_row(
            "SELECT sync_cursor IS NULL FROM sources WHERE id=?1 AND kind IN ('subsonic','jellyfin')
             AND json_type(options_json, '$.libraryIds')='array'",
            [source_id],
            |row| row.get(0),
        )
        .optional()?;
    if scope == Some(true) {
        let mut changed = HashSet::new();
        // A download already in the missing grace period must survive expiry too.
        let mut downloads = tx.prepare_cached(
            "UPDATE track_versions SET missing_since=NULL WHERE source_id=?1 AND missing_since IS NOT NULL
             AND id IN (SELECT version_id FROM downloads) RETURNING track_id",
        )?;
        for track in downloads.query_map([source_id], |row| row.get::<_, i64>(0))? {
            changed.insert(track?);
        }
        let mut remove = tx.prepare_cached(
            "DELETE FROM track_versions WHERE source_id=?1 AND item=?2
             AND NOT EXISTS(SELECT 1 FROM downloads WHERE version_id=track_versions.id)
             RETURNING track_id",
        )?;
        for item in items {
            if let Some(track) = remove
                .query_row((source_id, item), |row| row.get::<_, i64>(0))
                .optional()?
            {
                changed.insert(track);
            }
        }
        for track in changed {
            tidy(tx, track)?;
        }
        return Ok(());
    }
    {
        let mut mark = tx.prepare_cached(
            "UPDATE track_versions SET missing_since = ?1 WHERE source_id = ?2 AND item = ?3 AND missing_since IS NULL
             AND (?4 OR NOT EXISTS(SELECT 1 FROM downloads WHERE version_id=track_versions.id))",
        )?;
        for item in items {
            mark.execute(params![began_at, source_id, item, scope.is_none()])?;
        }
    }
    let pairs: Vec<(i64, i64)> = {
        let mut stmt = tx.prepare_cached(
            "SELECT DISTINCT o.id, n.id FROM tracks o \
             JOIN track_versions ov ON ov.track_id = o.id \
             JOIN track_versions nv ON nv.source_id = ov.source_id AND nv.album_id IS ov.album_id \
             JOIN tracks n ON n.id = nv.track_id \
             WHERE ov.source_id = ?1 AND ov.missing_since = ?2 AND nv.missing_since IS NULL \
               AND n.added_at >= ?3 AND o.id <> n.id AND o.match_key = n.match_key \
               AND abs(o.duration_ms - n.duration_ms) <= 2000 AND n.pin IS NULL \
               AND NOT EXISTS(SELECT 1 FROM track_versions x WHERE x.track_id = o.id AND x.missing_since IS NULL) \
               AND (SELECT count(*) FROM track_versions x WHERE x.track_id = n.id) = 1",
        )?;
        stmt.query_map(params![source_id, began_at, began_at], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut old_counts = HashMap::new();
    let mut new_counts = HashMap::new();
    for &(old, new) in &pairs {
        *old_counts.entry(old).or_insert(0usize) += 1;
        *new_counts.entry(new).or_insert(0usize) += 1;
    }
    for (old, new) in pairs {
        if old_counts.get(&old) == Some(&1) && new_counts.get(&new) == Some(&1) {
            let _ = unite(tx, old, new)?;
        }
    }
    let tracks: Vec<i64> = {
        let mut stmt = tx.prepare_cached(
            "SELECT DISTINCT track_id FROM track_versions WHERE source_id = ?1 AND missing_since = ?2",
        )?;
        stmt.query_map(params![source_id, began_at], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for track in tracks {
        renew(tx, track)?;
    }
    Ok(())
}

/// An item the scan found unchanged. A missing item is only known again when rule 2 still allows its song.
pub(super) fn unchanged(tx: &Transaction<'_>, source_id: i64, items: &[String]) -> rusqlite::Result<()> {
    let mut scratch = UpsertStats::default();
    // Most rescans only confirm present files. Fetch full metadata only for
    // returning versions, in the original scan order for matching.
    let mut returning = HashSet::new();
    for batch in items.chunks(500) {
        let sql = format!(
            "SELECT item FROM track_versions WHERE source_id = ? AND item IN ({}) AND missing_since IS NOT NULL",
            super::marks(batch.len())
        );
        let args = std::iter::once(&source_id as &dyn ToSql).chain(batch.iter().map(|item| item as &dyn ToSql));
        let mut stmt = tx.prepare_cached(&sql)?;
        for row in stmt.query_map(params_from_iter(args), |row| row.get::<_, String>(0))? {
            returning.insert(row?);
        }
    }
    let choose_sql = ChooseSql::new();
    for item in items {
        if !returning.remove(item) {
            continue;
        }
        let Some(stored) = load(tx, source_id, item)? else {
            continue;
        };
        if stored.missing_since.is_none() {
            continue;
        }
        let meta = parse_meta(&stored.meta_json)?;
        let duration_ms = u32::try_from(stored.duration_ms).unwrap_or(0);
        let disc_no = stored.disc_no.and_then(|value| u16::try_from(value).ok());
        let track_no = stored.track_no.and_then(|value| u16::try_from(value).ok());
        let (chosen, pin) = choose(
            tx,
            &choose_sql,
            ChooseInput {
                source_id,
                item,
                key: &meta.key,
                mbid: meta.mbid.as_deref(),
                duration_ms,
                album_id: stored.album_id,
                disc_no,
                track_no,
            },
        )?;
        match chosen {
            Some(track) if track == stored.track_id => {
                tx.prepare_cached("UPDATE track_versions SET missing_since = NULL WHERE id = ?1")?
                    .execute([stored.version_id])?;
                renew(tx, track)?;
                if let Some(album_id) = stored.album_id {
                    twice(tx, album_id, &meta.key, meta.mbid.as_deref(), duration_ms, &mut scratch)?;
                }
            }
            chosen => {
                let target = match chosen {
                    Some(track) => track,
                    None => {
                        let added_at: i64 = tx
                            .prepare_cached("SELECT added_at FROM tracks WHERE id = ?1")?
                            .query_row([stored.track_id], |row| row.get(0))?;
                        let match_key = match &pin {
                            Some(pin) => format!("{}#{pin}", meta.key),
                            None => meta.key.clone(),
                        };
                        tx.prepare_cached(
                            "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at, pin) \
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        )?
                        .execute(params![
                            stored.title,
                            meta.sort_title,
                            stored.duration_ms,
                            match_key,
                            added_at,
                            pin,
                        ])?;
                        tx.last_insert_rowid()
                    }
                };
                tx.prepare_cached("UPDATE track_versions SET missing_since = NULL WHERE id = ?1")?
                    .execute([stored.version_id])?;
                move_version(tx, stored.version_id, target)?;
                tidy(tx, stored.track_id)?;
                if let Some(album_id) = stored.album_id {
                    twice(tx, album_id, &meta.key, meta.mbid.as_deref(), duration_ms, &mut scratch)?;
                }
            }
        }
    }
    Ok(())
}

pub(super) fn expire(tx: &Transaction<'_>, before: i64) -> rusqlite::Result<()> {
    let tracks: Vec<i64> = {
        let mut stmt = tx.prepare_cached(
            "SELECT DISTINCT track_id FROM track_versions WHERE missing_since IS NOT NULL AND missing_since < ?1",
        )?;
        stmt.query_map([before], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.prepare_cached("DELETE FROM track_versions WHERE missing_since IS NOT NULL AND missing_since < ?1")?
        .execute([before])?;
    tidy_tracks(tx, &tracks)
}

pub(super) fn remove_source(tx: &Transaction<'_>, source_id: i64) -> rusqlite::Result<()> {
    let tracks: Vec<i64> = {
        let mut stmt = tx.prepare_cached("SELECT DISTINCT track_id FROM track_versions WHERE source_id = ?1")?;
        stmt.query_map([source_id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    tx.prepare_cached("DELETE FROM sources WHERE id = ?1")?
        .execute([source_id])?;
    tidy_tracks(tx, &tracks)
}

pub(super) fn set_enabled(tx: &Transaction<'_>, source_id: i64, on: bool) -> rusqlite::Result<()> {
    tx.prepare_cached("UPDATE sources SET enabled = ?1 WHERE id = ?2")?
        .execute(params![on, source_id])?;
    renew_source_tracks(tx, source_id)?;
    // The playlists of this source keep songs of others as well, but only while it is on.
    tx.prepare_cached(
        "UPDATE tracks SET hidden = (SELECT hidden FROM track_visibility WHERE track_id = tracks.id) WHERE id IN \
         (SELECT i.track_id FROM playlist_items i JOIN playlists p ON p.id = i.playlist_id WHERE p.source_id = ?1)",
    )?
    .execute([source_id])?;
    Ok(())
}

pub(super) fn join(
    tx: &Transaction<'_>,
    keep: TrackId,
    merge: TrackId,
) -> rusqlite::Result<Result<(), au_contracts::error::CoreError>> {
    let keep_exists: bool = tx
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)")?
        .query_row([keep.0], |row| row.get(0))?;
    let merge_exists: bool = tx
        .prepare_cached("SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)")?
        .query_row([merge.0], |row| row.get(0))?;
    if !keep_exists || !merge_exists {
        return Ok(Err(not_found("track")));
    }
    if !unite(tx, keep.0, merge.0)? {
        return Ok(Err(au_contracts::error::CoreError::new(
            au_contracts::error::ErrorCode::Conflict,
            "two different lyrics for one language",
        )));
    }
    let keep_pin: Option<String> = tx
        .prepare_cached("SELECT pin FROM tracks WHERE id = ?1")?
        .query_row([keep.0], |row| row.get(0))?;
    let pin = match keep_pin {
        Some(pin) => pin,
        None => unique_pin(tx, format!("joined-{}", keep.0))?,
    };
    tx.prepare_cached("UPDATE tracks SET pin = ?1 WHERE id = ?2")?
        .execute(params![pin, keep.0])?;
    tx.prepare_cached(
        "INSERT INTO track_pins(source_id, item, pin) \
         SELECT source_id, item, ?1 FROM track_versions WHERE track_id = ?2 \
         ON CONFLICT(source_id, item) DO UPDATE SET pin = excluded.pin",
    )?
    .execute(params![pin, keep.0])?;
    Ok(Ok(()))
}

fn unique_pin(tx: &Transaction<'_>, base: String) -> rusqlite::Result<String> {
    let mut candidate = base.clone();
    let mut suffix = 1u32;
    loop {
        let taken: bool = tx
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM tracks WHERE pin = ?1)")?
            .query_row([candidate.as_str()], |row| row.get(0))?;
        if !taken {
            return Ok(candidate);
        }
        candidate = format!("{base}-{suffix}");
        suffix += 1;
    }
}

pub(super) fn split(
    tx: &Transaction<'_>,
    version: VersionId,
) -> rusqlite::Result<Result<(TrackId, TrackId), au_contracts::error::CoreError>> {
    let row = tx
        .prepare_cached("SELECT v.track_id, v.source_id, v.item, v.meta_json FROM track_versions v WHERE v.id = ?1")?
        .query_row([version.0], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .optional()?;
    let Some((old_track, source_id, item, meta_json)) = row else {
        return Ok(Err(not_found("version")));
    };
    let meta = parse_meta(&meta_json)?;
    let new_track = copy_track(tx, old_track)?;
    let pin = unique_pin(tx, format!("split-{new_track}"))?;
    let match_key = format!("{}#{pin}", meta.key);
    tx.prepare_cached("UPDATE tracks SET pin = ?1, match_key = ?2 WHERE id = ?3")?
        .execute(params![pin, match_key, new_track])?;
    tx.prepare_cached(
        "INSERT INTO track_pins(source_id, item, pin) VALUES (?1, ?2, ?3) \
         ON CONFLICT(source_id, item) DO UPDATE SET pin = excluded.pin",
    )?
    .execute(params![source_id, item, pin])?;
    move_version(tx, version.0, new_track)?;
    tidy(tx, old_track)?;
    Ok(Ok((TrackId(old_track), TrackId(new_track))))
}
