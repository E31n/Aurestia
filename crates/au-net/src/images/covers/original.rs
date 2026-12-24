//! Fetching and caching the original bytes of a cover, shared by all callers.

use std::sync::Arc;

use au_contracts::error::ErrorCode;
use au_contracts::ids::CoverId;
use au_contracts::rt::BoxFut;
use futures_util::FutureExt;

use super::super::decode::{MAX_COVER_SIDE, validate_image};
use super::{FetchFlight, FetchOut, Inner, MISSING_TTL_MS, Missing, lock, missing_error, parse_hash, sha256_hex};

pub(super) async fn load_original(inner: Arc<Inner>, id: CoverId) -> FetchOut {
    if let Some(error) = missing_error(&inner, id) {
        return Err(error);
    }
    if let Some(original) = cached_original(&inner, id).await {
        return Ok(original);
    }
    let shared = join_fetch(&inner, id);
    let result = shared.await;
    cleanup_fetch(&inner, id);
    result
}

fn join_fetch(inner: &Arc<Inner>, id: CoverId) -> FetchFlight {
    let mut state = lock(&inner.state);
    if let Some(weak) = state.fetch_flights.get(&id.0) {
        if let Some(shared) = weak.upgrade() {
            return shared;
        }
    }
    let task_inner = inner.clone();
    let future: BoxFut<'static, FetchOut> = Box::pin(async move { fetch_and_store(task_inner, id).await });
    let shared = future.shared();
    if let Some(weak) = shared.downgrade() {
        state.fetch_flights.insert(id.0, weak);
    }
    shared
}

fn cleanup_fetch(inner: &Arc<Inner>, id: CoverId) {
    let mut state = lock(&inner.state);
    let done = state
        .fetch_flights
        .get(&id.0)
        .is_some_and(|weak| weak.upgrade().is_none());
    if done {
        state.fetch_flights.remove(&id.0);
    }
}

async fn fetch_and_store(inner: Arc<Inner>, id: CoverId) -> FetchOut {
    let fetch = inner.fetch.clone();
    let fetched = fetch.fetch(id).await;
    let bytes = match fetched {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.code == ErrorCode::NotFound {
                let until = inner.rt.unix_ms().saturating_add(MISSING_TTL_MS);
                lock(&inner.state).missing.insert(
                    id.0,
                    Missing {
                        until,
                        error: error.clone(),
                    },
                );
            }
            return Err(error);
        }
    };
    if let Err(error) = validate_image(&bytes, MAX_COVER_SIDE) {
        return Err(error);
    }
    let hash = sha256_hex(&bytes);
    let path = inner.image_path(&hash, "orig");
    if inner.store_file(&path, &bytes).await {
        inner
            .store_index(&inner.index_path(&format!("{}.orig", id.0)), &hash)
            .await;
        let mut state = lock(&inner.state);
        state.origins.insert(id.0, hash);
        state.origin_absent.remove(&id.0);
        state.missing.remove(&id.0);
    }
    Ok(Arc::new(bytes))
}

async fn cached_original(inner: &Arc<Inner>, id: CoverId) -> Option<Arc<Vec<u8>>> {
    let hash = origin_hash(inner, id).await?;
    let path = inner.image_path(&hash, "orig");
    let guard = inner.begin_use(&path)?;
    let bytes = match inner.files.read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => {
            drop(guard);
            forget_origin(inner, id);
            inner.discard(&path).await;
            return None;
        }
    };
    if sha256_hex(&bytes) != hash {
        drop(guard);
        forget_origin(inner, id);
        inner.discard(&path).await;
        return None;
    }
    guard.touch(bytes.len() as u64);
    Some(Arc::new(bytes))
}

async fn origin_hash(inner: &Arc<Inner>, id: CoverId) -> Option<String> {
    {
        let state = lock(&inner.state);
        if let Some(hash) = state.origins.get(&id.0) {
            return Some(hash.clone());
        }
        if state.origin_absent.contains(&id.0) {
            return None;
        }
    }
    let found = match inner.files.read(&inner.index_path(&format!("{}.orig", id.0))).await {
        Ok(bytes) => parse_hash(&bytes),
        Err(_) => None,
    };
    let mut state = lock(&inner.state);
    match &found {
        Some(hash) => {
            state.origins.insert(id.0, hash.clone());
            state.origin_absent.remove(&id.0);
        }
        None => {
            state.origin_absent.insert(id.0);
        }
    }
    found
}

fn forget_origin(inner: &Arc<Inner>, id: CoverId) {
    let mut state = lock(&inner.state);
    state.origins.remove(&id.0);
    state.origin_absent.insert(id.0);
}
