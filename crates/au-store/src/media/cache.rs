//! Cached playback files and their least-recently-used eviction.

use au_contracts::error::CoreError;
use au_contracts::ids::UnixMs;
use au_contracts::rt::BoxFut;
use rusqlite::params;

use super::MediaRepo;

/// One file kept in the playback cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheEntry {
    pub key: String,
    pub kind: String,
    pub path: String,
    pub bytes: u64,
    pub last_used_at: UnixMs,
}

impl MediaRepo {
    /// Records a cached file and marks it used at `now`. An entry with the same key is updated and touched.
    pub fn cache_touch(
        &self,
        kind: &str,
        key: &str,
        path: &str,
        bytes: u64,
        now: UnixMs,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let kind = kind.to_owned();
        let key = key.to_owned();
        let path = path.to_owned();
        let bytes = i64::try_from(bytes).unwrap_or(i64::MAX);
        Box::pin(async move {
            db.write::<()>("media.cache_touch", move |tx| {
                tx.execute(
                    "INSERT INTO cache_entries(key, kind, path, bytes, last_used_at) VALUES (?1, ?2, ?3, ?4, ?5) \
                     ON CONFLICT(key) DO UPDATE SET kind = excluded.kind, path = excluded.path, \
                     bytes = excluded.bytes, last_used_at = excluded.last_used_at",
                    params![key, kind, path, bytes, now],
                )?;
                Ok(())
            })
            .await
        })
    }

    /// Every entry of one kind, least recently used first.
    pub fn cache_entries(&self, kind: &str) -> BoxFut<'static, Result<Vec<CacheEntry>, CoreError>> {
        let db = self.db.clone();
        let kind = kind.to_owned();
        Box::pin(async move {
            db.read(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT key, kind, path, bytes, last_used_at FROM cache_entries \
                     WHERE kind = ?1 ORDER BY last_used_at, key",
                )?;
                let rows = stmt.query_map([kind.as_str()], |row| {
                    Ok(CacheEntry {
                        key: row.get(0)?,
                        kind: row.get(1)?,
                        path: row.get(2)?,
                        bytes: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                        last_used_at: row.get(4)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
        })
    }

    /// Check that each candidate still belongs to the playback cache, leaving
    /// the row intact until the offline worker has actually removed the file.
    pub async fn cache_unpinned(
        &self,
        kind: &str,
        candidates: Vec<(String, String)>,
    ) -> Result<Vec<(String, String)>, CoreError> {
        let kind = kind.to_owned();
        self.db
            .read(move |conn| {
                let mut eligible = conn.prepare(
                    "SELECT 1 FROM cache_entries WHERE kind = ?1 AND key = ?2 AND path = ?3
                 AND NOT EXISTS (SELECT 1 FROM downloads WHERE path = ?3)",
                )?;
                let mut result = Vec::new();
                for (key, path) in candidates {
                    if eligible.exists(params![kind, key, path])? {
                        result.push((key, path));
                    }
                }
                Ok(result)
            })
            .await
    }

    /// Forget only files that were unlinked successfully or already absent.
    pub async fn cache_forget(&self, kind: &str, removed: Vec<(String, String)>) -> Result<(), CoreError> {
        let kind = kind.to_owned();
        self.db
            .write("media.cache_forget", move |tx| {
                let mut delete = tx.prepare(
                    "DELETE FROM cache_entries WHERE kind = ?1 AND key = ?2 AND path = ?3
                 AND NOT EXISTS (SELECT 1 FROM downloads WHERE path = ?3)",
                )?;
                for (key, path) in removed {
                    delete.execute(params![kind, key, path])?;
                }
                Ok(())
            })
            .await
    }

    /// Evicts the least recently used entries of one kind until their bytes are at most `limit`, and returns them
    /// so their files can be removed. An entry whose path is a finished download is pinned and never evicted.
    pub fn cache_evict(&self, kind: &str, limit: u64) -> BoxFut<'static, Result<Vec<CacheEntry>, CoreError>> {
        let db = self.db.clone();
        let kind = kind.to_owned();
        Box::pin(async move {
            db.write::<Vec<CacheEntry>>("media.cache_evict", move |tx| {
                let rows = {
                    let mut stmt = tx.prepare(
                        "SELECT ce.key, ce.kind, ce.path, ce.bytes, ce.last_used_at, \
                                EXISTS(SELECT 1 FROM downloads d WHERE d.path = ce.path AND d.state = 'done') \
                         FROM cache_entries ce WHERE ce.kind = ?1 ORDER BY ce.last_used_at, ce.key",
                    )?;
                    let rows = stmt.query_map([kind.as_str()], |row| {
                        let entry = CacheEntry {
                            key: row.get(0)?,
                            kind: row.get(1)?,
                            path: row.get(2)?,
                            bytes: u64::try_from(row.get::<_, i64>(3)?).unwrap_or(0),
                            last_used_at: row.get(4)?,
                        };
                        let pinned: bool = row.get(5)?;
                        Ok((entry, pinned))
                    })?;
                    let mut out = Vec::new();
                    for row in rows {
                        out.push(row?);
                    }
                    out
                };
                let mut total = rows
                    .iter()
                    .fold(0u64, |sum, (entry, _)| sum.saturating_add(entry.bytes));
                let mut evicted = Vec::new();
                let mut delete = tx.prepare("DELETE FROM cache_entries WHERE key = ?1")?;
                for (entry, pinned) in rows {
                    if total <= limit {
                        break;
                    }
                    if pinned {
                        continue;
                    }
                    delete.execute([entry.key.as_str()])?;
                    total = total.saturating_sub(entry.bytes);
                    evicted.push(entry);
                }
                Ok(evicted)
            })
            .await
        })
    }
}
