//! Which song an item belongs to. The rules and the SQL follow `plan/tools/songs.py`.

use rusqlite::{OptionalExtension, Transaction, named_params, params};

use super::unite::unite;

pub(super) struct ChooseSql {
    expected: String,
    fits: String,
}

impl ChooseSql {
    pub(super) fn new() -> Self {
        let others = "SELECT 1 FROM track_versions v WHERE v.track_id = t.id AND v.missing_since IS NULL \
            AND NOT (v.source_id = :source AND v.item = :item)";
        let beside = |old: &str| {
            format!(
                "EXISTS({others} AND v.source_id = :source AND v.album_id = :{old}album \
                 AND NOT ifnull(ifnull(v.disc_no, 1) = ifnull(:{old}disc, 1) AND v.track_no = :{old}no, 0))"
            )
        };
        let share = |what: &str, old: &str| {
            format!("EXISTS({others} AND json_extract(v.meta_json, '$.{what}') = :{old}{what})")
        };
        let place = |extra: &str| {
            format!(
                "EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id = t.id AND v.album_id = :album \
                 AND ifnull(v.disc_no, 1) = ifnull(:disc, 1) AND v.track_no = :no{extra})"
            )
        };
        let key_cond = format!(
            "iif(t.id IS :known, ifnull(:key = :old_key, 0) OR {}, t.match_key = :key)",
            share("key", "")
        );
        let mbid_cond = format!(
            "iif(t.id IS :known, ifnull(:mbid = :old_mbid, 0) OR {}, t.mbid = :mbid)",
            share("mbid", "")
        );
        let beside_cur = beside("");
        let beside_old = beside("old_");
        let share_key_old = share("key", "old_");
        let share_mbid_old = share("mbid", "old_");
        let place_current_source = place(" AND v.source_id = :source");
        let place_all = place("");
        let reserved = "EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id = t.id AND v.source_id = :source \
            AND v.album_id = :album AND v.missing_since IS NOT NULL AND v.item <> :item)";
        let expected = format!(
            "SELECT 1 FROM tracks t WHERE t.id = :known AND NOT {beside_cur} \
             AND (t.match_key = :old_key OR t.mbid = :old_mbid OR {share_key_old} OR {share_mbid_old})"
        );
        let fits = format!(
            "SELECT t.id FROM tracks t \
             WHERE (t.match_key = :key OR t.mbid = :mbid OR t.id = :known) \
             AND t.id IS NOT :leaves \
             AND ({key_cond} OR {mbid_cond}) \
             AND instr(t.match_key, '#') = 0 \
             AND abs(t.duration_ms - :ms) <= 2000 \
             AND NOT {beside_cur} AND NOT {beside_old} \
             AND (:known IS NOT NULL OR NOT {reserved} OR {place_current_source}) \
             ORDER BY (:known IS NOT NULL AND {key_cond}) DESC, {place_all} DESC, \
               t.id IS :known DESC, \
               (:known IS NULL AND ifnull(t.mbid = :mbid, 0)) DESC, \
               (:known IS NULL AND EXISTS(SELECT 1 FROM track_versions v WHERE v.track_id = t.id \
                 AND v.source_id = :source AND ifnull(v.disc_no, 1) = ifnull(:disc, 1) AND v.track_no = :no)) DESC, \
               abs(t.duration_ms - :ms), t.id \
             LIMIT 1"
        );
        Self { expected, fits }
    }
}

pub(super) struct ChooseInput<'a> {
    pub(super) source_id: i64,
    pub(super) item: &'a str,
    pub(super) key: &'a str,
    pub(super) mbid: Option<&'a str>,
    pub(super) duration_ms: u32,
    pub(super) album_id: Option<i64>,
    pub(super) disc_no: Option<u16>,
    pub(super) track_no: Option<u16>,
}

/// Returns the track an item should be put on (None for a new one) and the pin such a new track gets.
pub(super) fn choose(
    tx: &Transaction<'_>,
    sql: &ChooseSql,
    input: ChooseInput<'_>,
) -> rusqlite::Result<(Option<i64>, Option<String>)> {
    let ChooseInput {
        source_id,
        item,
        key,
        mbid,
        duration_ms,
        album_id,
        disc_no,
        track_no,
    } = input;
    let pin: Option<String> = tx
        .prepare_cached("SELECT pin FROM track_pins WHERE source_id = ?1 AND item = ?2")?
        .query_row(params![source_id, item], |row| row.get(0))
        .optional()?;
    if let Some(pin) = pin.filter(|pin| !pin.is_empty()) {
        let track: Option<i64> = tx
            .prepare_cached("SELECT id FROM tracks WHERE pin = ?1")?
            .query_row([pin.as_str()], |row| row.get(0))
            .optional()?;
        return Ok((track, Some(pin)));
    }
    let disc = disc_no.map(i64::from);
    let no = track_no.map(i64::from);
    let ms = i64::from(duration_ms);
    let old = tx
        .prepare_cached(
            "SELECT track_id, \
             json_extract(meta_json, '$.key') = :key \
               AND json_extract(meta_json, '$.mbid') IS :mbid \
               AND album_id IS :album AND disc_no IS :disc AND track_no IS :no, \
             missing_since IS NOT NULL, \
             json_extract(meta_json, '$.key'), json_extract(meta_json, '$.mbid'), \
             album_id, disc_no, track_no \
             FROM track_versions WHERE source_id = :source AND item = :item",
        )?
        .query_row(
            named_params! {
                ":source": source_id,
                ":item": item,
                ":key": key,
                ":mbid": mbid,
                ":album": album_id,
                ":disc": disc,
                ":no": no,
            },
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, Option<i64>>(7)?,
                ))
            },
        )
        .optional()?;
    let (mut known, same, away, old_key, old_mbid, mut old_album, old_disc, old_no) = match old {
        Some((track, same, away, old_key, old_mbid, old_album, old_disc, old_no)) => (
            Some(track),
            same.unwrap_or(0) != 0,
            away.unwrap_or(0) != 0,
            old_key,
            old_mbid,
            old_album,
            old_disc,
            old_no,
        ),
        None => (None, false, false, None, None, None, None, None),
    };
    if away {
        let still_known: Option<i64> = tx
            .prepare_cached(&sql.expected)?
            .query_row(
                named_params! {
                    ":known": known,
                    ":old_key": old_key,
                    ":old_mbid": old_mbid,
                    ":source": source_id,
                    ":item": item,
                    ":album": album_id,
                    ":disc": disc,
                    ":no": no,
                },
                |row| row.get(0),
            )
            .optional()?;
        if still_known.is_none() {
            known = None;
            old_album = None;
        }
    }
    if known.is_some() && same {
        return Ok((known, None));
    }
    let alone = if let Some(track) = known {
        let shared: Option<i64> = tx
            .prepare_cached(
                "SELECT 1 FROM tracks t WHERE t.id = :known AND EXISTS(\
                 SELECT 1 FROM track_versions v WHERE v.track_id = t.id AND v.missing_since IS NULL \
                 AND NOT (v.source_id = :source AND v.item = :item))",
            )?
            .query_row(
                named_params! {
                    ":known": track,
                    ":source": source_id,
                    ":item": item,
                },
                |row| row.get(0),
            )
            .optional()?;
        shared.is_none()
    } else {
        false
    };
    let leaves = if alone { known } else { None };
    let fits: Option<i64> = tx
        .prepare_cached(&sql.fits)?
        .query_row(
            named_params! {
                ":known": known,
                ":leaves": leaves,
                ":key": key,
                ":mbid": mbid,
                ":ms": ms,
                ":album": album_id,
                ":disc": disc,
                ":no": no,
                ":source": source_id,
                ":item": item,
                ":old_key": old_key,
                ":old_mbid": old_mbid,
                ":old_album": old_album,
                ":old_disc": old_disc,
                ":old_no": old_no,
            },
            |row| row.get(0),
        )
        .optional()?;
    if !alone {
        return Ok((fits, None));
    }
    if let (Some(track), Some(other)) = (known, fits) {
        let _ = unite(tx, track, other)?;
    }
    Ok((known, None))
}
