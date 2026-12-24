//! Search: results while typing, forgiving typos, accents, word order and romanised Japanese.

mod entities;
mod hits;
mod index;
mod lyrics;
mod query;
mod read;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::task::{Context, Poll};

use au_contracts::engine::SearchHits;
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::rt::BoxFut;
use nucleo_matcher::{Config, Matcher};

use self::hits::build_hits;
use self::index::{
    Candidate, Entry, Index, MemoryStage, load_entries_after, load_entries_by_ids, merge_candidates, patch_entries,
    scan_index,
};
use self::query::{Query, score_haystack};
use self::read::{fts_lyric_ids, fts_track_ids};
use crate::db::Db;

const MAX_LIMIT: usize = 500;
const MAX_CANDIDATES: usize = 500;
const WARM_CHUNK: usize = 2_000;
const REINDEX_CHUNK: usize = 500;

/// Searches the library. Copies share one in-memory list.
#[derive(Clone)]
pub struct SearchRepo {
    db: Db,
    shared: Arc<Shared>,
}

struct Shared {
    index: RwLock<Index>,
}

fn read_index(shared: &Shared) -> RwLockReadGuard<'_, Index> {
    shared.index.read().unwrap_or_else(PoisonError::into_inner)
}

fn write_index(shared: &Shared) -> RwLockWriteGuard<'_, Index> {
    shared.index.write().unwrap_or_else(PoisonError::into_inner)
}

impl SearchRepo {
    pub fn new(db: Db) -> Self {
        Self {
            db,
            shared: Arc::new(Shared {
                index: RwLock::new(Index::default()),
            }),
        }
    }

    /// FTS5 finds candidates now; the in-memory list is scanned for typos and word order once it is warm.
    pub fn search(&self, text: &str, limit: u32) -> BoxFut<'static, Result<SearchHits, CoreError>> {
        let query = Query::parse(text);
        let limit = usize::try_from(limit).unwrap_or(usize::MAX).min(MAX_LIMIT);
        let db = self.db.clone();
        let shared = Arc::clone(&self.shared);
        Box::pin(async move {
            if limit == 0 || query.is_empty() {
                return Ok(SearchHits::default());
            }
            let cap = limit.saturating_mul(4).clamp(64, MAX_CANDIDATES);
            let expression = query.fts_expression();
            let fts_limit = i64::try_from(cap).unwrap_or(i64::MAX);
            let (fts_tracks, fts_lyrics) = db
                .read(move |conn| {
                    let tracks = fts_track_ids(conn, &expression, fts_limit)?;
                    let lyrics = fts_lyric_ids(conn, &expression, fts_limit)?;
                    Ok((tracks, lyrics))
                })
                .await?;

            let MemoryStage {
                ready,
                scored: mut candidates,
                fallback,
            } = scan_index(&shared, &query, &fts_tracks, cap);
            let fallback_ids = if ready { fallback } else { fts_tracks };
            if !fallback_ids.is_empty() {
                let query_for_db = query.clone();
                let ids: Vec<i64> = fallback_ids.into_iter().map(|id| id.0).collect();
                let fallback = db
                    .read(move |conn| {
                        let entries = load_entries_by_ids(conn, &ids)?;
                        let mut matcher = Matcher::new(Config::DEFAULT);
                        let mut scored = Vec::with_capacity(entries.len());
                        for entry in &entries {
                            if let Some(score) =
                                score_haystack(&query_for_db, &entry.title, &entry.haystack, entry.mask, &mut matcher)
                            {
                                scored.push(Candidate {
                                    id: entry.id,
                                    score,
                                    play_count: entry.play_count,
                                    liked: entry.liked,
                                });
                            }
                        }
                        Ok(scored)
                    })
                    .await?;
                candidates.extend(fallback);
            }
            let scored = merge_candidates(candidates);
            let track_ids: Vec<TrackId> = scored.iter().take(limit).map(|candidate| candidate.id).collect();
            let derive: Vec<Candidate> = scored.iter().take(cap).copied().collect();
            drop(scored);
            let query_for_db = query;
            let hits = db
                .read(move |conn| build_hits(conn, &query_for_db, &track_ids, &derive, &fts_lyrics, limit))
                .await?;
            Ok(hits)
        })
    }

    /// Brings the in-memory list up to date for these songs. Hidden or gone songs leave it.
    pub fn reindex(&self, ids: Vec<TrackId>) -> BoxFut<'static, Result<(), CoreError>> {
        reindex_impl(self.db.clone(), Arc::clone(&self.shared), ids)
    }

    /// Builds the in-memory list in portions, so the worker behind the browser can keep playing sound.
    pub fn warm(&self) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        let shared = Arc::clone(&self.shared);
        Box::pin(async move {
            {
                let mut index = write_index(&shared);
                index.rebuilding = true;
            }
            let entries = match collect_warm_entries(&db).await {
                Ok(entries) => entries,
                Err(err) => {
                    let mut index = write_index(&shared);
                    index.rebuilding = false;
                    return Err(err);
                }
            };
            let dirty = {
                let mut index = write_index(&shared);
                index.entries = entries;
                index.ready = true;
                index.rebuilding = false;
                std::mem::take(&mut index.dirty)
            };
            if !dirty.is_empty() {
                reindex_impl(db, shared, dirty.into_iter().collect()).await?;
            }
            Ok(())
        })
    }
}

async fn collect_warm_entries(db: &Db) -> Result<Vec<Entry>, CoreError> {
    let mut entries = Vec::new();
    let mut after = 0i64;
    loop {
        let cursor = after;
        let chunk = db
            .read(move |conn| load_entries_after(conn, cursor, WARM_CHUNK))
            .await?;
        let full = chunk.len() == WARM_CHUNK;
        if let Some(last) = chunk.last() {
            after = last.id.0;
        }
        entries.extend(chunk);
        if !full {
            break;
        }
        yield_once().await;
    }
    Ok(entries)
}

fn reindex_impl(db: Db, shared: Arc<Shared>, ids: Vec<TrackId>) -> BoxFut<'static, Result<(), CoreError>> {
    Box::pin(async move {
        if ids.is_empty() {
            return Ok(());
        }
        let mut wanted = ids;
        wanted.sort_by_key(|id| id.0);
        wanted.dedup();
        {
            let mut index = write_index(&shared);
            if !index.ready || index.rebuilding {
                index.dirty.extend(wanted.iter().copied());
                return Ok(());
            }
        }
        let mut updates: Vec<(TrackId, Option<Entry>)> = Vec::with_capacity(wanted.len());
        for chunk in wanted.chunks(REINDEX_CHUNK) {
            let chunk_ids: Vec<TrackId> = chunk.to_vec();
            let db_ids: Vec<i64> = chunk_ids.iter().map(|id| id.0).collect();
            let entries = db.read(move |conn| load_entries_by_ids(conn, &db_ids)).await?;
            let mut loaded: HashMap<i64, Entry> = entries.into_iter().map(|entry| (entry.id.0, entry)).collect();
            for id in chunk_ids {
                updates.push((id, loaded.remove(&id.0)));
            }
        }
        let mut index = write_index(&shared);
        if !index.ready || index.rebuilding {
            index.dirty.extend(wanted.iter().copied());
            return Ok(());
        }
        patch_entries(&mut index.entries, updates);
        Ok(())
    })
}

/// Gives the worker one turn to run other tasks between portions of `warm`.
async fn yield_once() {
    struct YieldOnce(bool);

    impl Future for YieldOnce {
        type Output = ();

        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            let this = self.as_mut().get_mut();
            if this.0 {
                Poll::Ready(())
            } else {
                this.0 = true;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    YieldOnce(false).await;
}
