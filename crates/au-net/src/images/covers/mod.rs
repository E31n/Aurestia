//! The cover cache: content-addressed files, shared fetches and least-recently-used trimming.

mod original;
mod prune;
mod trim;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::CoverData;
use au_contracts::error::CoreError;
use au_contracts::ids::{CoverId, UnixMs};
use au_contracts::platform::Files;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, Runtime};
use futures_util::FutureExt;
use futures_util::future::{Shared, WeakShared};
use sha2::{Digest, Sha256};

use super::decode::{MAX_COVER_SIDE, decode as decode_image, encode_jpeg};

/// Default byte limit for [`Covers::trim`]: 512 MiB.
pub const DEFAULT_CACHE_BYTES: u64 = 512 * 1024 * 1024;

/// Asks the right provider for the original bytes of a cover.
pub trait CoverFetch: MaybeSend + MaybeSync {
    fn fetch(&self, id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>>;
}

/// Sizes a cover can be stored at, measured on its longest side.
const BUCKETS: [u32; 5] = [64, 128, 256, 512, 1024];
/// How long a provider's `NotFound` answer is kept before asking again.
const MISSING_TTL_MS: i64 = 60 * 60 * 1000;

/// The cover cache. Pictures are stored under hashes of their own bytes; one fetch per cover is shared by everybody
/// who asks for it at the same time, and trimming drops what was used longest ago.
pub struct Covers {
    inner: Arc<Inner>,
}

struct Inner {
    files: Arc<dyn Files>,
    dir: String,
    fetch: Arc<dyn CoverFetch>,
    rt: Arc<dyn Runtime>,
    state: Mutex<State>,
    publishing: tokio::sync::RwLock<()>,
}

#[derive(Default)]
struct State {
    origins: BTreeMap<i64, String>,
    origin_absent: BTreeSet<i64>,
    buckets: BTreeMap<(i64, u32), String>,
    bucket_absent: BTreeSet<(i64, u32)>,
    missing: BTreeMap<i64, Missing>,
    files: BTreeMap<String, Tracked>,
    fetch_flights: BTreeMap<i64, FetchWeak>,
    bucket_flights: BTreeMap<(i64, u32), BucketWeak>,
}

struct Missing {
    until: UnixMs,
    error: CoreError,
}

struct Tracked {
    bytes: u64,
    last_used: UnixMs,
    active: u32,
    deleting: bool,
}

type FetchOut = Result<Arc<Vec<u8>>, CoreError>;
type BucketOut = Result<Arc<Bucket>, CoreError>;
type FetchFlight = Shared<BoxFut<'static, FetchOut>>;
type FetchWeak = WeakShared<BoxFut<'static, FetchOut>>;
type BucketFlight = Shared<BoxFut<'static, BucketOut>>;
type BucketWeak = WeakShared<BoxFut<'static, BucketOut>>;

struct Bucket {
    bytes: Vec<u8>,
    hash: String,
    stored: bool,
}

impl Covers {
    pub fn new(files: Arc<dyn Files>, dir: String, fetch: Arc<dyn CoverFetch>, rt: Arc<dyn Runtime>) -> Self {
        Self {
            inner: Arc::new(Inner {
                files,
                dir,
                fetch,
                rt,
                state: Mutex::new(State::default()),
                publishing: tokio::sync::RwLock::new(()),
            }),
        }
    }

    /// Playback may retry an earlier missing image without dropping downloaded
    /// data or interfering with ongoing, shared requests for this cover.
    pub fn retry_missing(&self, id: CoverId) {
        lock(&self.inner.state).missing.remove(&id.0);
    }

    pub async fn get(&self, id: CoverId, px: u32) -> Result<CoverData, CoreError> {
        let inner = self.inner.clone();
        let bucket = load_bucket(inner.clone(), id, bucket_for(px)).await?;
        Ok(into_cover_data(&inner, &bucket))
    }

    pub async fn original(&self, id: CoverId) -> Result<Vec<u8>, CoreError> {
        let original = original::load_original(self.inner.clone(), id).await?;
        Ok(original.to_vec())
    }

    pub fn trim(&self, max_bytes: u64) {
        let inner = self.inner.clone();
        self.inner
            .rt
            .spawn(
                "covers-trim",
                Box::pin(async move { trim::trim_covers(inner, max_bytes).await }),
            )
            .detach();
    }
}

impl Inner {
    fn path(&self, name: &str) -> String {
        if self.dir.is_empty() || self.dir.ends_with('/') {
            format!("{}{name}", self.dir)
        } else {
            format!("{}/{name}", self.dir)
        }
    }

    fn image_path(&self, hash: &str, extension: &str) -> String {
        self.path(&format!("{hash}.{extension}"))
    }

    fn index_path(&self, name: &str) -> String {
        self.path(&format!("index/{name}"))
    }
}

fn bucket_for(px: u32) -> u32 {
    BUCKETS.into_iter().find(|bucket| px <= *bucket).unwrap_or(1024)
}

fn into_cover_data(inner: &Inner, bucket: &Bucket) -> CoverData {
    let path = if bucket.stored {
        Some(inner.image_path(&bucket.hash, "jpg"))
    } else {
        None
    };
    #[cfg(not(target_family = "wasm"))]
    {
        match path {
            Some(path) => CoverData::Path(path),
            None => CoverData::Bytes(bucket.bytes.clone()),
        }
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = path;
        CoverData::Bytes(bucket.bytes.clone())
    }
}

fn missing_error(inner: &Arc<Inner>, id: CoverId) -> Option<CoreError> {
    let now = inner.rt.unix_ms();
    let mut state = lock(&inner.state);
    match state.missing.get(&id.0) {
        Some(missing) if now < missing.until => Some(missing.error.clone()),
        Some(_) => {
            state.missing.remove(&id.0);
            None
        }
        None => None,
    }
}

async fn load_bucket(inner: Arc<Inner>, id: CoverId, bucket: u32) -> BucketOut {
    if let Some(cached) = cached_bucket(&inner, id, bucket).await {
        return Ok(cached);
    }
    if let Some(error) = missing_error(&inner, id) {
        return Err(error);
    }
    let shared = join_bucket(&inner, id, bucket);
    let result = shared.await;
    cleanup_bucket(&inner, id, bucket);
    result
}

fn join_bucket(inner: &Arc<Inner>, id: CoverId, bucket: u32) -> BucketFlight {
    let key = (id.0, bucket);
    let mut state = lock(&inner.state);
    if let Some(weak) = state.bucket_flights.get(&key)
        && let Some(shared) = weak.upgrade()
    {
        return shared;
    }
    let task_inner = inner.clone();
    let future: BoxFut<'static, BucketOut> = Box::pin(async move { make_bucket(task_inner, id, bucket).await });
    let shared = future.shared();
    if let Some(weak) = shared.downgrade() {
        state.bucket_flights.insert(key, weak);
    }
    shared
}

fn cleanup_bucket(inner: &Arc<Inner>, id: CoverId, bucket: u32) {
    let key = (id.0, bucket);
    let mut state = lock(&inner.state);
    let done = state
        .bucket_flights
        .get(&key)
        .is_some_and(|weak| weak.upgrade().is_none());
    if done {
        state.bucket_flights.remove(&key);
    }
}

async fn make_bucket(inner: Arc<Inner>, id: CoverId, bucket: u32) -> BucketOut {
    let original = original::load_original(inner.clone(), id).await?;
    let decoded = decode_image(original.as_slice(), MAX_COVER_SIDE)?;
    let encoded = encode_jpeg(decoded, bucket)?;
    let hash = sha256_hex(&encoded);
    let path = inner.image_path(&hash, "jpg");
    let _publish = inner.publishing.read().await;
    let stored = inner.store_file(&path, &encoded).await;
    if stored {
        inner
            .store_index(&inner.index_path(&format!("{}.{}", id.0, bucket)), &hash)
            .await;
        let mut state = lock(&inner.state);
        state.buckets.insert((id.0, bucket), hash.clone());
        state.bucket_absent.remove(&(id.0, bucket));
    }
    Ok(Arc::new(Bucket {
        bytes: encoded,
        hash,
        stored,
    }))
}

async fn cached_bucket(inner: &Arc<Inner>, id: CoverId, bucket: u32) -> Option<Arc<Bucket>> {
    let hash = bucket_hash(inner, id, bucket).await?;
    let path = inner.image_path(&hash, "jpg");
    let guard = inner.begin_use(&path)?;
    let bytes = match inner.files.read(&path).await {
        Ok(bytes) => bytes,
        Err(_) => {
            drop(guard);
            forget_bucket(inner, id, bucket);
            inner.discard(&path).await;
            return None;
        }
    };
    if sha256_hex(&bytes) != hash {
        drop(guard);
        forget_bucket(inner, id, bucket);
        inner.discard(&path).await;
        return None;
    }
    guard.touch(bytes.len() as u64);
    Some(Arc::new(Bucket {
        bytes,
        hash,
        stored: true,
    }))
}

async fn bucket_hash(inner: &Arc<Inner>, id: CoverId, bucket: u32) -> Option<String> {
    let key = (id.0, bucket);
    {
        let state = lock(&inner.state);
        if let Some(hash) = state.buckets.get(&key) {
            return Some(hash.clone());
        }
        if state.bucket_absent.contains(&key) {
            return None;
        }
    }
    let found = match inner
        .files
        .read(&inner.index_path(&format!("{}.{}", id.0, bucket)))
        .await
    {
        Ok(bytes) => parse_hash(&bytes),
        Err(_) => None,
    };
    let mut state = lock(&inner.state);
    match &found {
        Some(hash) => {
            state.buckets.insert(key, hash.clone());
            state.bucket_absent.remove(&key);
        }
        None => {
            state.bucket_absent.insert(key);
        }
    }
    found
}

fn forget_bucket(inner: &Arc<Inner>, id: CoverId, bucket: u32) {
    let key = (id.0, bucket);
    let mut state = lock(&inner.state);
    state.buckets.remove(&key);
    state.bucket_absent.insert(key);
}

fn sha256_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let digest: &[u8] = digest.as_ref();
    let mut hex = String::with_capacity(64);
    for &byte in digest {
        hex.push(char::from(DIGITS[usize::from(byte >> 4)]));
        hex.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    hex
}

fn parse_hash(bytes: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?.trim();
    if text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Some(text.to_ascii_lowercase())
    } else {
        None
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
