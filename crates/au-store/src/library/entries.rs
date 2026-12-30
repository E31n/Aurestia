//! Whole play targets. A queue needs neither the tags nor the list of versions of each song.

use std::collections::BTreeSet;

use au_contracts::engine::{ItemOrigin, PlayTarget, QueueEntry};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, ArtistId, SourceId, TrackId};
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};

use super::filter::{track_filter, track_order};
use super::folder::{folder_rows, normalize_path};
use super::{LibraryRepo, not_found};

const COLUMNS: &str = "t.id, t.album_id, t.duration_ms, t.rating, t.last_played_at, \
    (SELECT artist_id FROM track_artists WHERE track_id = t.id ORDER BY position LIMIT 1)";

fn entry(row: &Row<'_>) -> rusqlite::Result<QueueEntry> {
    Ok(QueueEntry {
        track: TrackId(row.get(0)?),
        album: row.get::<_, Option<i64>>(1)?.map(AlbumId),
        duration_ms: row.get(2)?,
        rating: row.get(3)?,
        last_played_at: row.get(4)?,
        artist: row.get::<_, Option<i64>>(5)?.map(ArtistId),
        origin: ItemOrigin::Context,
    })
}

/// Use the supplied order, including duplicates. A deleted song leaves no hole.
fn ordered(conn: &Connection, ids: impl IntoIterator<Item = TrackId>) -> rusqlite::Result<Vec<QueueEntry>> {
    let sql = format!("SELECT {COLUMNS} FROM tracks t WHERE t.id = ?1 AND +t.hidden = 0");
    let mut lookup = conn.prepare_cached(&sql)?;
    let mut entries = Vec::new();
    for id in ids {
        if let Some(song) = lookup.query_row([id.0], entry).optional()? {
            entries.push(song);
        }
    }
    Ok(entries)
}

impl LibraryRepo {
    /// The engine resolves rules, mixes and live results before asking for stored entries.
    pub async fn queue_entries(&self, target: PlayTarget) -> Result<Vec<QueueEntry>, CoreError> {
        let (sql, values) = match target {
            PlayTarget::Tracks(ids) => return self.db.read(move |conn| ordered(conn, ids)).await,
            PlayTarget::List { filter, sort } => {
                let filter = track_filter(&filter)?;
                let order = track_order(sort);
                (
                    format!(
                        "SELECT {COLUMNS} FROM tracks t WHERE {} ORDER BY {order}",
                        filter.clause
                    ),
                    filter.params,
                )
            }
            PlayTarget::Liked => (
                format!(
                    "SELECT {COLUMNS} FROM tracks t JOIN track_state st ON st.track_id = t.id \
                         WHERE t.hidden = 0 AND t.liked = 1 ORDER BY st.liked_at DESC, t.added_at DESC, t.id DESC"
                ),
                vec![],
            ),
            PlayTarget::Playlist(id) => (
                format!(
                    "SELECT {COLUMNS} FROM playlist_items i JOIN tracks t ON t.id = i.track_id \
                         WHERE i.playlist_id = ?1 AND +t.hidden = 0 ORDER BY i.rank"
                ),
                vec![id.0.into()],
            ),
            // Only actual credits. An appearance on a compilation does not select all its other artists.
            PlayTarget::Artist(id) => (
                format!(
                    "SELECT {COLUMNS} FROM tracks t LEFT JOIN albums a ON a.id = t.album_id \
                         LEFT JOIN track_versions v ON v.id = (SELECT ver.id FROM track_versions ver \
                             JOIN sources s ON s.id = ver.source_id AND s.enabled WHERE ver.track_id = t.id \
                             AND ver.album_id IS t.album_id ORDER BY ver.missing_since IS NOT NULL, ver.id LIMIT 1) \
                         WHERE +t.hidden = 0 AND t.id IN (SELECT track_id FROM track_artists WHERE artist_id = ?1) \
                         ORDER BY coalesce(a.year, t.year) IS NULL, coalesce(a.year, t.year), a.sort_title, a.id, \
                                  ifnull(v.disc_no, 1), v.track_no IS NULL, v.track_no, t.sort_title, t.id"
                ),
                vec![id.0.into()],
            ),
            PlayTarget::Folder { source, path } => return self.folder_entries(source, path).await,
            _ => {
                return Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "this play target needs resolving first",
                ));
            }
        };
        self.db
            .read(move |conn| {
                conn.prepare_cached(&sql)?
                    .query_map(params_from_iter(values), entry)?
                    .collect()
            })
            .await
    }

    async fn folder_entries(&self, source: SourceId, path: String) -> Result<Vec<QueueEntry>, CoreError> {
        let prefix = normalize_path(&path);
        self.db
            .read(move |conn| {
                let Some(mut rows) = folder_rows(conn, source, &prefix)? else {
                    return Ok(None);
                };
                // Direct files before subfolders, with the same path order as the folder page.
                fn directory(path: &str) -> &str {
                    path.rsplit_once('/').map_or("", |(dir, _)| dir)
                }
                rows.sort_by(|(_, a), (_, b)| directory(a).cmp(directory(b)));
                let mut seen = BTreeSet::new();
                let ids = rows
                    .into_iter()
                    .filter_map(|(id, _)| seen.insert(id).then_some(TrackId(id)));
                ordered(conn, ids).map(Some)
            })
            .await?
            .ok_or_else(|| not_found("source"))
    }

    /// Read only the like flag for a live result, even if it gained a library ID after search.
    pub async fn source_likes(
        &self,
        source: SourceId,
        items: Vec<String>,
    ) -> Result<std::collections::BTreeMap<String, bool>, CoreError> {
        self.db
            .read(move |conn| {
                let mut lookup = conn.prepare_cached(
                    "SELECT t.liked FROM track_versions v JOIN tracks t ON t.id = v.track_id \
                 WHERE v.source_id = ?1 AND v.item = ?2",
                )?;
                let mut likes = std::collections::BTreeMap::new();
                for item in items {
                    if let Some(liked) = lookup
                        .query_row((source.0, &item), |row| row.get::<_, bool>(0))
                        .optional()?
                    {
                        likes.insert(item, liked);
                    }
                }
                Ok(likes)
            })
            .await
    }

    /// Restrict lookups to the current live-search page, even in a very large library.
    pub async fn matching_items(
        &self,
        source: SourceId,
        items: Vec<String>,
    ) -> Result<std::collections::BTreeMap<String, TrackId>, CoreError> {
        if items.is_empty() {
            return Ok(Default::default());
        }
        self.db
            .read(move |conn| {
                let mut found = std::collections::BTreeMap::new();
                for chunk in items.chunks(500) {
                    let placeholders = std::iter::repeat_n("?", chunk.len()).collect::<Vec<_>>().join(",");
                    let sql = format!(
                        "SELECT item,track_id FROM track_versions WHERE source_id=? AND item IN ({placeholders})"
                    );
                    let mut stmt = conn.prepare(&sql)?;
                    let mut args: Vec<&dyn rusqlite::ToSql> = vec![&source.0];
                    args.extend(chunk.iter().map(|s| s as &dyn rusqlite::ToSql));
                    for row in stmt.query_map(args.as_slice(), |r| Ok((r.get::<_, String>(0)?, TrackId(r.get(1)?))))? {
                        let (item, id) = row?;
                        found.insert(item, id);
                    }
                }
                Ok(found)
            })
            .await
    }

    /// Source item names remain unambiguous even for pinned versions and matching titles.
    pub async fn item_tracks(&self, source: SourceId, items: Vec<String>) -> Result<Vec<TrackId>, CoreError> {
        let ids = self
            .db
            .read(move |conn| {
                let mut lookup =
                    conn.prepare_cached("SELECT track_id FROM track_versions WHERE source_id = ?1 AND item = ?2")?;
                let mut ids = Vec::with_capacity(items.len());
                for item in items {
                    let Some(id) = lookup.query_row((source.0, item), |row| row.get(0)).optional()? else {
                        return Ok(None);
                    };
                    ids.push(TrackId(id));
                }
                Ok(Some(ids))
            })
            .await?;
        ids.ok_or_else(|| not_found("source item"))
    }
}
