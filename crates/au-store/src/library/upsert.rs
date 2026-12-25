//! Storing scanned items. One transaction per batch of 500, made by the caller.

use au_contracts::library::{KeyedAlbum, KeyedTrack, UpsertStats};
use au_contracts::provider::RemoteTrack;
use rusqlite::{OptionalExtension, Transaction, params};

use super::choose::{ChooseInput, ChooseSql, choose};
use super::renew::{VersionMeta, codec_str, encode_meta, ensure_artist, ensure_cover, renew, tidy};
use super::stored::{load, size_i64};
use super::twice::twice;
use super::unite::move_version;

pub(super) fn upsert_batch(
    tx: &Transaction<'_>,
    source: au_contracts::ids::SourceId,
    tracks: &[KeyedTrack],
) -> rusqlite::Result<UpsertStats> {
    tx.set_prepared_statement_cache_capacity(64);
    let mut stats = UpsertStats::default();
    let choose_sql = ChooseSql::new();
    for track in tracks {
        upsert_one(tx, source, track, &mut stats, &choose_sql)?;
    }
    Ok(stats)
}

fn ensure_album(
    tx: &Transaction<'_>,
    album: Option<&KeyedAlbum>,
    remote: &RemoteTrack,
) -> rusqlite::Result<Option<i64>> {
    let Some(album) = album else {
        return Ok(None);
    };
    let existing: Option<i64> = tx
        .prepare_cached("SELECT id FROM albums WHERE match_key = ?1")?
        .query_row([album.key.as_str()], |row| row.get(0))
        .optional()?;
    if let Some(id) = existing {
        return Ok(Some(id));
    }
    let artist_id = match &album.artist {
        Some(artist) => Some(ensure_artist(tx, &artist.name, &artist.key)?),
        None => None,
    };
    let artist_sort = album.artist.as_ref().map(|artist| artist.name.as_str()).unwrap_or("");
    tx.prepare_cached(
        "INSERT INTO albums(title, sort_title, artist_id, year, mbid, match_key, cover_id, compilation, added_at, \
         artist_sort) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, ?9)",
    )?
    .execute(params![
        album.title,
        album.title,
        artist_id,
        remote.year,
        remote.mbid_album,
        album.key,
        album.compilation,
        remote.added_at.unwrap_or(0),
        artist_sort,
    ])?;
    Ok(Some(tx.last_insert_rowid()))
}

fn merge_last(current: Option<i64>, incoming: Option<i64>) -> Option<i64> {
    let merged = current.unwrap_or(0).max(incoming.unwrap_or(0));
    if merged == 0 { None } else { Some(merged) }
}

fn seen_changes(tx: &Transaction<'_>, version_id: i64, remote: &RemoteTrack) -> rusqlite::Result<bool> {
    let fields: [(&str, Option<i64>); 2] = [
        ("liked", remote.liked.map(|on| if on { 1 } else { 0 })),
        ("rating", remote.rating.map(i64::from)),
    ];
    for (field, value) in fields {
        let Some(value) = value else {
            continue;
        };
        let current: Option<Option<i64>> = tx
            .prepare_cached("SELECT seen FROM version_state WHERE version_id = ?1 AND field = ?2")?
            .query_row(params![version_id, field], |row| row.get(0))
            .optional()?;
        if current != Some(Some(value)) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn apply_seen(tx: &Transaction<'_>, version_id: i64, remote: &RemoteTrack) -> rusqlite::Result<()> {
    if remote.liked.is_none() && remote.rating.is_none() {
        return Ok(());
    }
    let mut stmt = tx.prepare_cached(
        "INSERT INTO version_state(version_id, field, seen) VALUES (?1, ?2, ?3) \
         ON CONFLICT(version_id, field) DO UPDATE SET seen = excluded.seen",
    )?;
    if let Some(liked) = remote.liked {
        stmt.execute(params![version_id, "liked", if liked { 1i64 } else { 0 }])?;
    }
    if let Some(rating) = remote.rating {
        stmt.execute(params![version_id, "rating", i64::from(rating)])?;
    }
    Ok(())
}

fn play_state_changes(tx: &Transaction<'_>, track_id: i64, remote: &RemoteTrack) -> rusqlite::Result<bool> {
    if remote.play_count.unwrap_or(0) == 0 && remote.last_played_at.unwrap_or(0) <= 0 {
        return Ok(false);
    }
    let current: Option<(i64, Option<i64>)> = tx
        .prepare_cached("SELECT play_count, last_played_at FROM track_state WHERE track_id = ?1")?
        .query_row([track_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let (current_play, current_last) = current.unwrap_or((0, None));
    let new_play = current_play.max(remote.play_count.map(i64::from).unwrap_or(0));
    let new_last = merge_last(current_last, remote.last_played_at);
    Ok(new_play != current_play || new_last != current_last)
}

fn apply_play_stats(tx: &Transaction<'_>, track_id: i64, remote: &RemoteTrack) -> rusqlite::Result<()> {
    if remote.play_count.unwrap_or(0) == 0 && remote.last_played_at.unwrap_or(0) <= 0 {
        return Ok(());
    }
    let current: Option<(i64, Option<i64>)> = tx
        .prepare_cached("SELECT play_count, last_played_at FROM track_state WHERE track_id = ?1")?
        .query_row([track_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    let (current_play, current_last) = current.unwrap_or((0, None));
    let new_play = current_play.max(remote.play_count.map(i64::from).unwrap_or(0));
    let new_last = merge_last(current_last, remote.last_played_at);
    if new_play == current_play && new_last == current_last {
        return Ok(());
    }
    if current.is_some() {
        tx.prepare_cached("UPDATE track_state SET play_count = ?1, last_played_at = ?2 WHERE track_id = ?3")?
            .execute(params![new_play, new_last, track_id])?;
    } else {
        tx.prepare_cached("INSERT INTO track_state(track_id, play_count, last_played_at) VALUES (?1, ?2, ?3)")?
            .execute(params![track_id, new_play, new_last])?;
    }
    Ok(())
}

fn upsert_one(
    tx: &Transaction<'_>,
    source: au_contracts::ids::SourceId,
    keyed: &KeyedTrack,
    stats: &mut UpsertStats,
    choose_sql: &ChooseSql,
) -> rusqlite::Result<()> {
    let remote = &keyed.remote;
    let meta = VersionMeta {
        sort_title: keyed.sort_title.clone(),
        reading: keyed.reading.clone(),
        artists: keyed.artists.clone(),
        album_artist: keyed.album.as_ref().and_then(|album| album.artist.clone()),
        genres: remote.genres.clone(),
        mbid: remote.mbid_recording.clone(),
        key: keyed.key.clone(),
    };
    let meta_json = encode_meta(&meta)?;
    let album_id = ensure_album(tx, keyed.album.as_ref(), remote)?;
    let cover_id = ensure_cover(tx, source.0, remote.cover_key.as_deref())?;
    let stored = load(tx, source.0, &remote.item)?;
    if let Some(stored) = &stored
        && stored.missing_since.is_none()
        && stored.matches(remote, album_id, cover_id, &meta)?
    {
        let pin: Option<String> = tx
            .prepare_cached("SELECT pin FROM track_pins WHERE source_id = ?1 AND item = ?2")?
            .query_row(params![source.0, remote.item.as_str()], |row| row.get(0))
            .optional()?;
        let redirected = if let Some(pin) = pin.filter(|pin| !pin.is_empty()) {
            let track: Option<i64> = tx
                .prepare_cached("SELECT id FROM tracks WHERE pin = ?1")?
                .query_row([pin.as_str()], |row| row.get(0))
                .optional()?;
            track != Some(stored.track_id)
        } else {
            false
        };
        if !redirected {
            let seen = seen_changes(tx, stored.version_id, remote)?;
            let played = play_state_changes(tx, stored.track_id, remote)?;
            if !seen && !played {
                stats.unchanged += 1;
                return Ok(());
            }
            if seen {
                apply_seen(tx, stored.version_id, remote)?;
            }
            if played {
                apply_play_stats(tx, stored.track_id, remote)?;
            }
            stats.updated += 1;
            return Ok(());
        }
    }
    // A source that does not say how long a song is takes nothing away from what was learned by playing it.
    let duration_ms = match &stored {
        Some(stored) if remote.duration_ms == 0 => u32::try_from(stored.duration_ms).unwrap_or(0),
        _ => remote.duration_ms,
    };
    let old_track = stored.as_ref().map(|stored| stored.track_id);
    let (chosen, pin) = choose(
        tx,
        choose_sql,
        ChooseInput {
            source_id: source.0,
            item: remote.item.as_str(),
            key: &keyed.key,
            mbid: remote.mbid_recording.as_deref(),
            duration_ms,
            album_id,
            disc_no: remote.disc_no,
            track_no: remote.track_no,
        },
    )?;
    let track = match chosen {
        Some(id) => id,
        None => {
            let match_key = match &pin {
                Some(pin) => format!("{}#{pin}", keyed.key),
                None => keyed.key.clone(),
            };
            tx.prepare_cached(
                "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at, pin) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?
            .execute(params![
                remote.title,
                keyed.sort_title,
                duration_ms,
                match_key,
                remote.added_at.unwrap_or(0),
                pin,
            ])?;
            stats.new_tracks += 1;
            tx.last_insert_rowid()
        }
    };
    tx.prepare_cached(
        "INSERT INTO track_versions(track_id, source_id, item, title, album_id, disc_no, track_no, year, \
         duration_ms, cover_id, rg_track_db, rg_track_peak, rg_album_db, rg_album_peak, meta_json, path, \
         codec, sample_rate_hz, bit_depth, channels, bitrate_kbps, size_bytes, modified_at, joined) \
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, \
           ?22, ?23, ifnull(max(joined), 0) + 1 FROM track_versions WHERE track_id = ?1 \
         ON CONFLICT(source_id, item) DO UPDATE SET track_id = excluded.track_id, title = excluded.title, \
           album_id = excluded.album_id, disc_no = excluded.disc_no, track_no = excluded.track_no, \
           year = excluded.year, duration_ms = excluded.duration_ms, cover_id = excluded.cover_id, \
           rg_track_db = excluded.rg_track_db, rg_track_peak = excluded.rg_track_peak, \
           rg_album_db = excluded.rg_album_db, rg_album_peak = excluded.rg_album_peak, \
           meta_json = excluded.meta_json, path = excluded.path, codec = excluded.codec, \
           sample_rate_hz = excluded.sample_rate_hz, bit_depth = excluded.bit_depth, channels = excluded.channels, \
           bitrate_kbps = excluded.bitrate_kbps, size_bytes = excluded.size_bytes, modified_at = excluded.modified_at, \
           missing_since = NULL",
    )?
    .execute(params![
        track,
        source.0,
        remote.item,
        remote.title,
        album_id,
        remote.disc_no,
        remote.track_no,
        remote.year,
        duration_ms,
        cover_id,
        remote.gain.track_db,
        remote.gain.track_peak,
        remote.gain.album_db,
        remote.gain.album_peak,
        meta_json,
        remote.path,
        codec_str(remote.format.codec),
        remote.format.sample_rate_hz,
        remote.format.bit_depth,
        remote.format.channels,
        remote.format.bitrate_kbps,
        size_i64(remote.size_bytes),
        remote.modified_at,
    ])?;
    let version_id: i64 = tx
        .prepare_cached("SELECT id FROM track_versions WHERE source_id = ?1 AND item = ?2")?
        .query_row(params![source.0, remote.item.as_str()], |row| row.get(0))?;
    if stored.is_none() {
        stats.new_versions += 1;
    } else {
        stats.updated += 1;
    }
    apply_seen(tx, version_id, remote)?;
    renew(tx, track)?;
    if let Some(old) = old_track
        && old != track
    {
        move_version(tx, version_id, track)?;
        tidy(tx, old)?;
    }
    if let Some(album_id) = album_id {
        twice(
            tx,
            album_id,
            &keyed.key,
            remote.mbid_recording.as_deref(),
            duration_ms,
            stats,
        )?;
    }
    let final_track: i64 = tx
        .prepare_cached("SELECT track_id FROM track_versions WHERE source_id = ?1 AND item = ?2")?
        .query_row(params![source.0, remote.item.as_str()], |row| row.get(0))?;
    apply_play_stats(tx, final_track, remote)?;
    Ok(())
}
