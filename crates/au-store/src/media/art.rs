//! Cached art and sounds, and their least-recently-used eviction.

use au_contracts::error::CoreError;
use au_contracts::ids::UnixMs;
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use super::MediaRepo;

/// One cached picture or sound.
#[derive(Clone, PartialEq, Eq)]
pub struct ArtCacheEntry {
    pub url: String,
    pub image_url: Option<String>,
    pub page_url: Option<String>,
    pub path: String,
    pub etag: Option<String>,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub fetched_at: UnixMs,
    pub last_used_at: UnixMs,
}

impl std::fmt::Debug for ArtCacheEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArtCacheEntry")
            .field("bytes", &self.bytes)
            .finish_non_exhaustive()
    }
}

fn raw_art(row: &rusqlite::Row<'_>) -> rusqlite::Result<ArtCacheEntry> {
    Ok(ArtCacheEntry {
        url: row.get(0)?,
        image_url: row.get(1)?,
        page_url: row.get(2)?,
        path: row.get(3)?,
        etag: row.get(4)?,
        width: u32::try_from(row.get::<_, i64>(5)?).unwrap_or(0),
        height: u32::try_from(row.get::<_, i64>(6)?).unwrap_or(0),
        bytes: u64::try_from(row.get::<_, i64>(7)?).unwrap_or(0),
        fetched_at: row.get(8)?,
        last_used_at: row.get(9)?,
    })
}

fn used_by_preset(entry: &ArtCacheEntry, docs: &[String]) -> bool {
    let candidates = [
        Some(entry.url.as_str()),
        entry.image_url.as_deref(),
        entry.page_url.as_deref(),
    ];
    docs.iter().any(|doc| {
        candidates
            .iter()
            .copied()
            .flatten()
            .any(|candidate| !candidate.is_empty() && doc.contains(candidate))
    })
}

impl MediaRepo {
    /// One cached art entry.
    pub fn art(&self, url: &str) -> BoxFut<'static, Result<Option<ArtCacheEntry>, CoreError>> {
        let db = self.db.clone();
        let url = url.to_owned();
        Box::pin(async move {
            db.read(move |conn| {
                conn.query_row(
                    "SELECT url, image_url, page_url, path, etag, width, height, bytes, fetched_at, last_used_at \
                     FROM art_cache WHERE url = ?1",
                    [url.as_str()],
                    raw_art,
                )
                .optional()
            })
            .await
        })
    }

    /// Adds or replaces one cached art entry.
    pub fn save_art(&self, entry: ArtCacheEntry) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let width = i64::from(entry.width);
        let height = i64::from(entry.height);
        let bytes = i64::try_from(entry.bytes).unwrap_or(i64::MAX);
        Box::pin(async move {
            db.write::<()>("media.save_art", move |tx| {
                tx.execute(
                    "INSERT INTO art_cache(url, image_url, page_url, path, etag, width, height, bytes, fetched_at, last_used_at) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
                     ON CONFLICT(url) DO UPDATE SET image_url = excluded.image_url, page_url = excluded.page_url, \
                     path = excluded.path, etag = excluded.etag, width = excluded.width, height = excluded.height, \
                     bytes = excluded.bytes, fetched_at = excluded.fetched_at, last_used_at = excluded.last_used_at",
                    params![
                        entry.url,
                        entry.image_url,
                        entry.page_url,
                        entry.path,
                        entry.etag,
                        width,
                        height,
                        bytes,
                        entry.fetched_at,
                        entry.last_used_at,
                    ],
                )?;
                Ok(())
            })
            .await
        })
    }

    /// Marks a cached art entry as used at `now`.
    pub fn art_touch(&self, url: &str, now: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let url = url.to_owned();
        Box::pin(async move {
            db.write::<()>("media.art_touch", move |tx| {
                tx.execute(
                    "UPDATE art_cache SET last_used_at = ?1 WHERE url = ?2",
                    params![now, url],
                )?;
                Ok(())
            })
            .await
        })
    }

    /// Removes one cached art entry and answers its path, so the caller can delete the file.
    pub fn remove_art(&self, url: &str) -> BoxFut<'static, Result<Option<String>, CoreError>> {
        let db = self.db.clone();
        let url = url.to_owned();
        Box::pin(async move {
            db.write::<Option<String>>("media.remove_art", move |tx| {
                let path: Option<String> = tx
                    .query_row("SELECT path FROM art_cache WHERE url = ?1", [url.as_str()], |row| {
                        row.get::<_, String>(0)
                    })
                    .optional()?;
                tx.execute("DELETE FROM art_cache WHERE url = ?1", [url.as_str()])?;
                Ok(path)
            })
            .await
        })
    }

    /// Evicts the least recently used art entries until their bytes are at most `limit`, and returns them so their
    /// files can be removed. Art referenced by a saved preset is never evicted.
    pub fn art_evict(&self, limit: u64) -> BoxFut<'static, Result<Vec<ArtCacheEntry>, CoreError>> {
        self.art_evict_except(limit, Default::default())
    }

    /// Also keep art pinned by the current editor, even before the preset is committed.
    pub fn art_evict_except(
        &self,
        limit: u64,
        pinned: std::collections::BTreeSet<String>,
    ) -> BoxFut<'static, Result<Vec<ArtCacheEntry>, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Vec<ArtCacheEntry>>("media.art_evict", move |tx| {
                let docs = {
                    let mut stmt = tx.prepare("SELECT doc_json FROM home_presets")?;
                    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
                    let mut docs = Vec::new();
                    for row in rows {
                        docs.push(row?);
                    }
                    docs
                };
                let entries = {
                    let mut stmt = tx.prepare(
                        "SELECT url, image_url, page_url, path, etag, width, height, bytes, fetched_at, last_used_at \
                         FROM art_cache ORDER BY last_used_at, url",
                    )?;
                    let rows = stmt.query_map([], raw_art)?;
                    let mut entries = Vec::new();
                    for row in rows {
                        entries.push(row?);
                    }
                    entries
                };
                let mut total = entries.iter().fold(0u64, |sum, entry| sum.saturating_add(entry.bytes));
                let mut evicted = Vec::new();
                let mut delete = tx.prepare("DELETE FROM art_cache WHERE url = ?1")?;
                for entry in entries {
                    if total <= limit {
                        break;
                    }
                    if pinned.contains(&entry.url) || used_by_preset(&entry, &docs) {
                        continue;
                    }
                    delete.execute([entry.url.as_str()])?;
                    total = total.saturating_sub(entry.bytes);
                    evicted.push(entry);
                }
                Ok(evicted)
            })
            .await
        })
    }
}
