//! A song that comes twice on an album is two songs. Port of `Library.twice` in `plan/tools/songs.py`.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::library::UpsertStats;
use rusqlite::{Transaction, params};

use super::renew::tidy;
use super::unite::{copy_track, differ, move_version, unite};

#[derive(Clone)]
struct FileRow {
    version: i64,
    track: i64,
    source: i64,
    place: Option<i64>,
    key: Option<String>,
    mbid: Option<String>,
}

struct AwayEntry {
    track: i64,
    files: Vec<(i64, i64)>,
}

fn away_add(away: &mut Vec<AwayEntry>, track: i64, version: i64, to: i64) {
    if let Some(entry) = away.iter_mut().find(|entry| entry.track == track) {
        if let Some((_, target)) = entry.files.iter_mut().find(|(file, _)| *file == version) {
            *target = to;
        } else {
            entry.files.push((version, to));
        }
    } else {
        away.push(AwayEntry {
            track,
            files: vec![(version, to)],
        });
    }
}

pub(super) fn twice(
    tx: &Transaction<'_>,
    album_id: i64,
    key: &str,
    mbid: Option<&str>,
    duration_ms: u32,
    stats: &mut UpsertStats,
) -> rusqlite::Result<()> {
    let files: Vec<FileRow> = {
        let mut stmt = tx.prepare_cached(
            "SELECT v.id, v.track_id, v.source_id, ifnull(v.disc_no, 1) * 10000 + v.track_no, \
             json_extract(v.meta_json, '$.key'), json_extract(v.meta_json, '$.mbid') \
             FROM track_versions v WHERE v.album_id = ?1 AND v.missing_since IS NULL \
             AND abs(v.duration_ms - ?2) <= 2000 \
             AND NOT EXISTS(SELECT 1 FROM track_pins p WHERE p.source_id = v.source_id AND p.item = v.item) \
             ORDER BY v.id",
        )?;
        let rows = stmt.query_map(params![album_id, i64::from(duration_ms)], |row| {
            Ok(FileRow {
                version: row.get(0)?,
                track: row.get(1)?,
                source: row.get(2)?,
                place: row.get(3)?,
                key: row.get(4)?,
                mbid: row.get(5)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut names: BTreeSet<String> = BTreeSet::new();
    names.insert(key.to_owned());
    if let Some(mbid) = mbid {
        names.insert(mbid.to_owned());
    }
    loop {
        let mut next = names.clone();
        for file in &files {
            let connected = file.key.as_ref().is_some_and(|value| names.contains(value))
                || file.mbid.as_ref().is_some_and(|value| names.contains(value));
            if connected {
                if let Some(value) = &file.key {
                    next.insert(value.clone());
                }
                if let Some(value) = &file.mbid {
                    next.insert(value.clone());
                }
            }
        }
        if next.len() == names.len() {
            break;
        }
        names = next;
    }
    let family: Vec<FileRow> = files
        .iter()
        .filter(|file| {
            file.place.is_some()
                && (file.key.as_ref().is_some_and(|value| names.contains(value))
                    || file.mbid.as_ref().is_some_and(|value| names.contains(value)))
        })
        .cloned()
        .collect();
    let at: BTreeSet<(i64, i64)> = family
        .iter()
        .filter_map(|file| file.place.map(|place| (file.source, place)))
        .collect();
    let sources: BTreeSet<i64> = at.iter().map(|(source, _)| *source).collect();
    if at.len() == sources.len() {
        return Ok(());
    }
    let family_versions: BTreeSet<i64> = family.iter().map(|file| file.version).collect();
    let mut neighbours: BTreeMap<(i64, i64), i64> = BTreeMap::new();
    for file in files.iter().rev() {
        if !family_versions.contains(&file.version) {
            neighbours.insert((file.track, file.source), file.version);
        }
    }
    let crowd = |track: i64, place: i64| -> Vec<i64> {
        let mut found = Vec::new();
        for (source, other_place) in &at {
            if *other_place == place {
                if let Some(version) = neighbours.get(&(track, *source)) {
                    found.push(*version);
                }
            }
        }
        found
    };
    let mut order: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    {
        let mut seek = tx.prepare_cached(
            "SELECT id FROM track_versions WHERE track_id = ?1 AND missing_since IS NULL ORDER BY joined",
        )?;
        let tracks: BTreeSet<i64> = family.iter().map(|file| file.track).collect();
        for track in tracks {
            let versions: Vec<i64> = seek
                .query_map([track], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            order.insert(track, versions);
        }
    }
    let mut bound: BTreeMap<i64, i64> = BTreeMap::new();
    for file in &family {
        let Some(place) = file.place else { continue };
        if let Some(first) = order.get(&file.track).and_then(|versions| versions.first()) {
            if *first == file.version {
                bound.insert(file.track, place);
            }
        }
    }
    let mut home: BTreeMap<i64, i64> = BTreeMap::new();
    for file in &family {
        let Some(place) = file.place else { continue };
        let track = file.track;
        if home.contains_key(&place)
            || home.values().any(|other| *other == track)
            || bound.get(&track).copied().unwrap_or(place) != place
        {
            continue;
        }
        let version_position = order
            .get(&track)
            .and_then(|versions| versions.iter().position(|v| *v == file.version));
        let Some(version_position) = version_position else {
            continue;
        };
        let earlier = crowd(track, place).iter().all(|other| {
            order
                .get(&track)
                .and_then(|versions| versions.iter().position(|v| v == other))
                .is_some_and(|other_position| version_position < other_position)
        });
        if earlier {
            home.insert(place, track);
        }
    }
    tx.execute_batch("SAVEPOINT album")?;
    let created_mark = stats.new_tracks;
    let mut away: Vec<AwayEntry> = Vec::new();
    for file in &family {
        let Some(place) = file.place else { continue };
        let target = if let Some(target) = home.get(&place) {
            *target
        } else {
            let target = copy_track(tx, file.track)?;
            stats.new_tracks += 1;
            home.insert(place, target);
            target
        };
        if target != file.track {
            away_add(&mut away, file.track, file.version, target);
        }
    }
    let mut heir: BTreeMap<i64, i64> = BTreeMap::new();
    for (track, place) in &bound {
        if let Some(target) = home.get(place) {
            if target != track {
                heir.insert(*track, *target);
            }
        }
    }
    for (place, track) in &home {
        for other in crowd(*track, *place) {
            let target = copy_track(tx, *track)?;
            stats.new_tracks += 1;
            away_add(&mut away, *track, other, target);
        }
    }
    let mut conflict = false;
    for entry in &away {
        for (_, target) in &entry.files {
            if differ(tx, entry.track, *target)? {
                conflict = true;
                break;
            }
        }
        if conflict {
            break;
        }
    }
    if conflict {
        tx.execute_batch("ROLLBACK TO album; RELEASE album;")?;
        stats.new_tracks = created_mark;
        return Ok(());
    }
    for entry in &away {
        for (version, target) in &entry.files {
            if heir.get(&entry.track) != Some(target) {
                move_version(tx, *version, *target)?;
            }
        }
    }
    for entry in &away {
        if let Some(target) = heir.get(&entry.track).copied() {
            let versions: Vec<i64> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT v.id FROM track_versions v WHERE v.track_id = ?1 AND v.missing_since IS NULL \
                     AND EXISTS(SELECT 1 FROM track_versions w WHERE w.track_id = ?2 AND w.source_id = v.source_id \
                       AND w.album_id = v.album_id AND w.missing_since IS NULL \
                       AND NOT ifnull(ifnull(v.disc_no, 1) = ifnull(w.disc_no, 1) AND v.track_no = w.track_no, 0))",
                )?;
                stmt.query_map(params![entry.track, target], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            };
            for version in versions {
                let fresh = copy_track(tx, entry.track)?;
                stats.new_tracks += 1;
                move_version(tx, version, fresh)?;
            }
            let _ = unite(tx, target, entry.track)?;
        } else {
            tidy(tx, entry.track)?;
        }
    }
    tx.execute_batch("RELEASE album")?;
    Ok(())
}
