//! Server portraits are independent of album art. A joint credit can use another
//! cover row whose key records the component IDs, so it survives cache eviction.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, CoverId, SourceId};

use super::{CoverRecord, MediaRepo};

// A NUL cannot be part of a provider URL. Only refer to older, positive IDs.
const COLLAGE: &str = "\0artist-collage:";

impl CoverRecord {
    pub fn collage_parts(&self) -> Option<Vec<CoverId>> {
        let keys = self.cover_key.strip_prefix(COLLAGE)?;
        let parts: Vec<_> = keys
            .split(',')
            .map(|id| id.parse::<i64>().ok().map(CoverId))
            .collect::<Option<_>>()?;
        ((2..=4).contains(&parts.len()) && parts.iter().all(|id| id.0 > 0 && id.0 < self.id.0)).then_some(parts)
    }
}

impl MediaRepo {
    /// A merged track's displayed name may have come from a different server.
    /// Only send back a name present in this version's own metadata, after sync.
    pub async fn artist_credit(&self, source: SourceId, artist: ArtistId) -> Result<Option<String>, CoreError> {
        use rusqlite::OptionalExtension as _;

        self.db
            .read(move |conn| {
                conn.query_row(
                    "SELECT json_extract(credit.value, '$.name')
                 FROM artists a JOIN artist_credits ac ON ac.artist_id=a.id
                 JOIN track_versions v ON v.track_id=ac.track_id
                 JOIN sources s ON s.id=v.source_id
                 JOIN json_each(v.meta_json, '$.artists') credit
                 WHERE a.id=?1 AND s.id=?2 AND s.enabled AND s.sync_cursor IS NOT NULL
                   AND v.missing_since IS NULL AND json_extract(credit.value, '$.key')=a.match_key
                 UNION ALL
                 SELECT json_extract(v.meta_json, '$.albumArtist.name')
                 FROM artists a JOIN albums al ON al.artist_id=a.id
                 JOIN track_versions v ON v.album_id=al.id
                 JOIN sources s ON s.id=v.source_id
                 WHERE a.id=?1 AND s.id=?2 AND s.enabled AND s.sync_cursor IS NOT NULL
                   AND v.missing_since IS NULL AND json_extract(v.meta_json, '$.albumArtist.key')=a.match_key
                 LIMIT 1",
                    (artist.0, source.0),
                    |row| row.get(0),
                )
                .optional()
            })
            .await
    }

    /// Restrict the server directory to artists actually credited by this source.
    pub async fn artist_credits(&self, source: SourceId) -> Result<Vec<(ArtistId, String)>, CoreError> {
        self.db
            .read(move |conn| {
                let mut query = conn.prepare(
                    "SELECT a.id,a.name FROM artists a WHERE a.id IN (
                    SELECT ta.artist_id FROM track_versions v JOIN track_artists ta ON ta.track_id=v.track_id
                    WHERE v.source_id=?1 AND v.missing_since IS NULL
                    UNION SELECT al.artist_id FROM track_versions v JOIN albums al ON al.id=v.album_id
                    WHERE v.source_id=?1 AND v.missing_since IS NULL)",
                )?;
                query
                    .query_map([source.0], |row| Ok((ArtistId(row.get(0)?), row.get(1)?)))?
                    .collect()
            })
            .await
    }

    pub async fn artist_collage(&self, source: SourceId, parts: &[CoverId]) -> Result<CoverId, CoreError> {
        if !(2..=4).contains(&parts.len()) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "a collage needs two to four pictures",
            ));
        }
        let ids = parts.iter().map(|id| id.0.to_string()).collect::<Vec<_>>().join(",");
        self.ensure_cover(source, &format!("{COLLAGE}{ids}")).await
    }

    /// A missing portrait falls back to the existing album cover. Do not erase
    /// pictures contributed by a different enabled source.
    pub async fn set_artist_pictures(
        &self,
        source: SourceId,
        changes: Vec<(ArtistId, Option<CoverId>)>,
    ) -> Result<bool, CoreError> {
        self.db
            .write("media.artist_pictures", move |tx| {
                let mut update = tx.prepare_cached(
                    "UPDATE artists SET cover_id=?1 WHERE id=?2 AND cover_id IS NOT ?1
                 AND EXISTS(SELECT 1 FROM sources WHERE id=?3 AND enabled)
                 AND (?1 IS NULL OR EXISTS(SELECT 1 FROM covers WHERE id=?1 AND source_id=?3))
                 AND (cover_id IS NULL OR EXISTS(
                    SELECT 1 FROM covers c JOIN sources s ON c.source_id=s.id
                    WHERE c.id=artists.cover_id AND (c.source_id=?3 OR NOT s.enabled)))",
                )?;
                let mut changed = false;
                for (artist, picture) in changes {
                    changed |= update.execute((picture.map(|p| p.0), artist.0, source.0))? != 0;
                }
                Ok(changed)
            })
            .await
    }

    /// Snapshot the high-water mark along with the live IDs. A scan can allocate
    /// newer IDs while the cache is walking the filesystem.
    pub async fn cover_usage(&self) -> Result<Option<(i64, BTreeSet<CoverId>)>, CoreError> {
        self.db
            .read(|conn| {
                let pending: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sources WHERE enabled AND last_sync_at IS NULL)",
                    [],
                    |r| r.get(0),
                )?;
                if pending {
                    return Ok(None);
                }
                let highest = conn.query_row(
                    "SELECT coalesce((SELECT seq FROM sqlite_sequence WHERE name='covers'),0)",
                    [],
                    |r| r.get(0),
                )?;
                let mut query = conn.prepare(
                    "SELECT cover_id FROM tracks UNION SELECT cover_id FROM track_versions
                 UNION SELECT cover_id FROM albums UNION SELECT cover_id FROM artists
                 UNION SELECT cover_id FROM playlists UNION SELECT cover_id FROM artist_credits
                 UNION SELECT cover_id FROM found_covers",
                )?;
                let mut used = BTreeSet::new();
                for id in query.query_map([], |r| r.get::<_, Option<i64>>(0))? {
                    if let Some(id) = id? {
                        used.insert(CoverId(id));
                    }
                }
                let mut portraits = conn.prepare(
                    "SELECT c.id,c.source_id,c.cover_key,c.content_hash,c.palette_json
                 FROM artists a JOIN covers c ON c.id=a.cover_id",
                )?;
                for row in portraits.query_map([], super::covers::raw_cover)? {
                    if let Some(parts) = row?.collage_parts() {
                        used.extend(parts);
                    }
                }
                Ok(Some((highest, used)))
            })
            .await
    }
}
