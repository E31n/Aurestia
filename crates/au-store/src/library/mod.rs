//! Songs, albums, artists, folders.

mod albums;
mod artists;
mod choose;
mod entries;
mod filter;
mod folder;
mod mutate;
#[cfg(not(target_family = "wasm"))]
mod readings;
mod renew;
mod stored;
mod tracks;
mod twice;
mod unite;
mod upsert;

use std::collections::BTreeMap;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::library::{KeyedTrack, UpsertStats};
use au_contracts::model::Trim;
use au_contracts::provider::Stamp;
use au_contracts::rt::BoxFut;

pub(crate) use self::albums::load_albums;
pub(crate) use self::artists::load_artists;
pub(crate) use self::filter::{track_filter, track_order};
pub(crate) use self::mutate::renew_source_tracks;
pub(crate) use self::tracks::load_tracks;
use crate::db::Db;

/// How many songs one transaction stores. In the browser the engine shares its only thread with the database, and an
/// intent of the user must not wait for more than 100 ms.
const BATCH: usize = if cfg!(target_family = "wasm") { 50 } else { 500 };

/// Counts for the library summary, without hidden songs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LibraryCounts {
    pub tracks: u32,
    pub albums: u32,
    pub artists: u32,
    pub total_ms: u64,
    pub analysed: u32,
}

#[derive(Clone)]
pub struct LibraryRepo {
    db: Db,
}

pub(super) fn not_found(what: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("{what} not found"))
}

pub(super) fn marks(count: usize) -> String {
    let mut out = String::with_capacity(count.saturating_mul(2));
    for index in 0..count {
        if index > 0 {
            out.push(',');
        }
        out.push('?');
    }
    out
}

impl LibraryRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Stores scanned items, one transaction per batch (500 natively, 50 on wasm).
    pub fn upsert(&self, source: SourceId, tracks: Vec<KeyedTrack>) -> BoxFut<'static, Result<UpsertStats, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let mut total = UpsertStats::default();
            let mut items = tracks.into_iter();
            loop {
                let batch: Vec<KeyedTrack> = items.by_ref().take(BATCH).collect();
                if batch.is_empty() {
                    break;
                }
                let stats = db
                    .write("library-upsert", move |tx| upsert::upsert_batch(tx, source, &batch))
                    .await?;
                total.new_tracks += stats.new_tracks;
                total.new_versions += stats.new_versions;
                total.updated += stats.updated;
                total.unchanged += stats.unchanged;
            }
            Ok(total)
        })
    }

    pub fn unchanged(&self, source: SourceId, items: Vec<String>) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-unchanged", move |tx| mutate::unchanged(tx, source.0, &items))
                .await
        })
    }

    pub fn known(&self, source: SourceId) -> BoxFut<'static, Result<BTreeMap<String, Stamp>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt = conn
                    .prepare_cached("SELECT item, size_bytes, modified_at FROM track_versions WHERE source_id = ?1")?;
                let rows: Vec<(String, Stamp)> = stmt
                    .query_map([source.0], |row| {
                        let size: Option<i64> = row.get(1)?;
                        Ok((
                            row.get::<_, String>(0)?,
                            Stamp {
                                size_bytes: size.and_then(|value| u64::try_from(value).ok()),
                                modified_at: row.get(2)?,
                            },
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                let mut out = BTreeMap::new();
                for (item, stamp) in rows {
                    out.insert(item, stamp);
                }
                Ok(out)
            })
            .await
        })
    }

    pub fn missing(
        &self,
        source: SourceId,
        items: Vec<String>,
        began_at: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-missing", move |tx| {
                mutate::missing(tx, source.0, &items, began_at)
            })
            .await
        })
    }

    pub fn expire(&self, before: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move { db.write("library-expire", move |tx| mutate::expire(tx, before)).await })
    }

    pub fn switched(&self, source: SourceId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-switched", move |tx| mutate::renew_source_tracks(tx, source.0))
                .await
        })
    }

    pub fn set_enabled(&self, source: SourceId, on: bool) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-source-enabled", move |tx| {
                mutate::set_enabled(tx, source.0, on)
            })
            .await
        })
    }

    pub fn remove_source(&self, source: SourceId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-remove-source", move |tx| mutate::remove_source(tx, source.0))
                .await
        })
    }

    /// Keep how long a version is when its source did not say. False: it was known already.
    pub fn learn_length(&self, version: VersionId, duration_ms: u32) -> BoxFut<'static, Result<bool, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-length", move |tx| {
                mutate::learn_length(tx, version.0, duration_ms)
            })
            .await
        })
    }

    /// Save the cut for subsequent loads. The caller validates it against the song's length.
    pub fn set_trim(&self, track: TrackId, trim: Trim) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            let changed = db
                .write("library-trim", move |tx| {
                    tx.execute(
                        "UPDATE tracks SET trim_start_ms = ?1, trim_end_ms = ?2 WHERE id = ?3",
                        rusqlite::params![trim.start_ms, trim.end_ms, track.0],
                    )
                })
                .await?;
            if changed == 0 {
                return Err(not_found("track"));
            }
            Ok(())
        })
    }

    pub fn join(&self, keep: TrackId, merge: TrackId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write("library-join", move |tx| mutate::join(tx, keep, merge))
                .await?
        })
    }

    pub fn split(&self, version: VersionId) -> BoxFut<'static, Result<TrackId, CoreError>> {
        let result = self.split_with_origin(version);
        Box::pin(async move { result.await.map(|(_, new)| new) })
    }

    /// Both identities from the same write, even when a scan is moving other versions.
    pub fn split_with_origin(&self, version: VersionId) -> BoxFut<'static, Result<(TrackId, TrackId), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move { db.write("library-split", move |tx| mutate::split(tx, version)).await? })
    }
}
