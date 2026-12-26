//! One row of `track_versions`, as stored, for comparing an upsert with what is there.

use rusqlite::{Connection, OptionalExtension, params};

use super::renew::{VersionMeta, codec_str, parse_meta};

pub(super) struct StoredVersion {
    pub(super) version_id: i64,
    pub(super) track_id: i64,
    pub(super) title: String,
    pub(super) album_id: Option<i64>,
    pub(super) disc_no: Option<i64>,
    pub(super) track_no: Option<i64>,
    pub(super) year: Option<i64>,
    pub(super) duration_ms: i64,
    pub(super) cover_id: Option<i64>,
    pub(super) rg_track_db: Option<f64>,
    pub(super) rg_track_peak: Option<f64>,
    pub(super) rg_album_db: Option<f64>,
    pub(super) rg_album_peak: Option<f64>,
    pub(super) meta_json: String,
    pub(super) path: Option<String>,
    pub(super) codec: String,
    pub(super) sample_rate_hz: Option<i64>,
    pub(super) bit_depth: Option<i64>,
    pub(super) channels: Option<i64>,
    pub(super) bitrate_kbps: Option<i64>,
    pub(super) size_bytes: Option<i64>,
    pub(super) modified_at: Option<i64>,
    pub(super) missing_since: Option<i64>,
}

pub(super) fn load(conn: &Connection, source_id: i64, item: &str) -> rusqlite::Result<Option<StoredVersion>> {
    conn.prepare_cached(
        "SELECT id, track_id, title, album_id, disc_no, track_no, year, duration_ms, cover_id, \
         rg_track_db, rg_track_peak, rg_album_db, rg_album_peak, meta_json, path, codec, \
         sample_rate_hz, bit_depth, channels, bitrate_kbps, size_bytes, modified_at, missing_since \
         FROM track_versions WHERE source_id = ?1 AND item = ?2",
    )?
    .query_row(params![source_id, item], |row| {
        Ok(StoredVersion {
            version_id: row.get(0)?,
            track_id: row.get(1)?,
            title: row.get(2)?,
            album_id: row.get(3)?,
            disc_no: row.get(4)?,
            track_no: row.get(5)?,
            year: row.get(6)?,
            duration_ms: row.get(7)?,
            cover_id: row.get(8)?,
            rg_track_db: row.get(9)?,
            rg_track_peak: row.get(10)?,
            rg_album_db: row.get(11)?,
            rg_album_peak: row.get(12)?,
            meta_json: row.get(13)?,
            path: row.get(14)?,
            codec: row.get(15)?,
            sample_rate_hz: row.get(16)?,
            bit_depth: row.get(17)?,
            channels: row.get(18)?,
            bitrate_kbps: row.get(19)?,
            size_bytes: row.get(20)?,
            modified_at: row.get(21)?,
            missing_since: row.get(22)?,
        })
    })
    .optional()
}

pub(super) fn size_i64(size: Option<u64>) -> Option<i64> {
    size.map(|value| i64::try_from(value).unwrap_or(i64::MAX))
}

impl StoredVersion {
    /// Whether every column and every part of the meta this upsert would write is already there.
    pub(super) fn matches(
        &self,
        source_item: &au_contracts::provider::RemoteTrack,
        album_id: Option<i64>,
        cover_id: Option<i64>,
        meta: &VersionMeta,
    ) -> rusqlite::Result<bool> {
        let same = self.title == source_item.title
            && self.album_id == album_id
            && self.disc_no == source_item.disc_no.map(i64::from)
            && self.track_no == source_item.track_no.map(i64::from)
            && self.year == source_item.year.map(i64::from)
            && (source_item.duration_ms == 0 || self.duration_ms == i64::from(source_item.duration_ms))
            && self.cover_id == cover_id
            && self.rg_track_db == source_item.gain.track_db.map(f64::from)
            && self.rg_track_peak == source_item.gain.track_peak.map(f64::from)
            && self.rg_album_db == source_item.gain.album_db.map(f64::from)
            && self.rg_album_peak == source_item.gain.album_peak.map(f64::from)
            && self.path.as_deref() == source_item.path.as_deref()
            && self.codec.as_str() == codec_str(source_item.format.codec)
            && self.sample_rate_hz == source_item.format.sample_rate_hz.map(i64::from)
            && self.bit_depth == source_item.format.bit_depth.map(i64::from)
            && self.channels == source_item.format.channels.map(i64::from)
            && self.bitrate_kbps == source_item.format.bitrate_kbps.map(i64::from)
            && self.size_bytes == size_i64(source_item.size_bytes)
            && self.modified_at == source_item.modified_at;
        if !same {
            return Ok(false);
        }
        let stored_meta = parse_meta(&self.meta_json)?;
        Ok(&stored_meta == meta)
    }
}
