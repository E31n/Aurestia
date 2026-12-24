//! An in-memory source with a replayable change feed. No wall clock or network.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaybackReport, PlaylistWrite, Providers, RemotePlaylist, RemoteTrack,
    ScanBatch, ScanSink, SimilarItem, SourceKind, Stamp, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, MaybeSend, Runtime};

use crate::{lock, now};

type Change = (String, Option<RemoteTrack>);

#[derive(Default)]
struct State {
    // Only the last change per item matters, even if it was removed and brought back.
    rows: BTreeMap<String, (u64, Option<RemoteTrack>)>,
    revision: u64,
    calls: Vec<String>,
    failure: Option<CoreError>,
    offline: bool,
}

impl State {
    fn change(&mut self, item: String, track: Option<RemoteTrack>) {
        self.revision += 1;
        self.rows.insert(item, (self.revision, track));
    }

    fn edit(&mut self, item: &str, update: impl FnOnce(&mut RemoteTrack)) -> Result<(), CoreError> {
        let Some((revision, Some(track))) = self.rows.get_mut(item) else {
            return Err(missing());
        };
        update(track);
        self.revision += 1;
        *revision = self.revision;
        Ok(())
    }
}

fn missing() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "unknown item")
}

pub struct FakeProvider {
    source: SourceId,
    flags: Capabilities,
    time: Option<(Arc<dyn Runtime>, u64)>,
    state: Mutex<State>,
}

impl FakeProvider {
    pub fn with(tracks: Vec<RemoteTrack>) -> Self {
        let mut state = State::default();
        for track in tracks {
            state.change(track.item.clone(), Some(track));
        }
        Self {
            source: SourceId(1),
            flags: Capabilities::INDEXABLE | Capabilities::CHANGE_FEED,
            time: None,
            state: Mutex::new(state),
        }
    }

    pub fn id(mut self, source: SourceId) -> Self {
        self.source = source;
        self
    }

    pub fn capabilities(mut self, flags: Capabilities) -> Self {
        self.flags = flags;
        self
    }

    pub fn latency(mut self, runtime: Arc<dyn Runtime>, ms: u64) -> Self {
        self.time = Some((runtime, ms));
        self
    }

    pub fn fail_next(&self, error: CoreError) {
        lock(&self.state).failure = Some(error);
    }

    pub fn go_offline(&self, offline: bool) {
        lock(&self.state).offline = offline;
    }

    pub fn calls(&self) -> Vec<String> {
        lock(&self.state).calls.clone()
    }

    pub fn tracks(&self) -> Vec<RemoteTrack> {
        lock(&self.state)
            .rows
            .values()
            .filter_map(|(_, row)| row.clone())
            .collect()
    }

    pub fn put(&self, track: RemoteTrack) {
        lock(&self.state).change(track.item.clone(), Some(track));
    }

    pub fn remove(&self, item: &str) {
        lock(&self.state).change(item.into(), None);
    }

    async fn wait(&self) {
        if let Some((runtime, ms)) = &self.time {
            runtime.sleep_ms(*ms).await;
        }
    }

    fn begin(&self, name: String, required: Capabilities) -> Result<(), CoreError> {
        let mut state = lock(&self.state);
        state.calls.push(name);
        if let Some(error) = state.failure.take() {
            return Err(error);
        }
        if state.offline {
            return Err(CoreError::new(ErrorCode::Offline, "source offline"));
        }
        if !self.flags.contains(required) {
            return Err(CoreError::new(ErrorCode::Unsupported, "source lacks this capability"));
        }
        Ok(())
    }

    fn call<'a, T: 'a>(
        &'a self,
        name: String,
        required: Capabilities,
        action: impl FnOnce(&mut State) -> Result<T, CoreError> + MaybeSend + 'a,
    ) -> BoxFut<'a, Result<T, CoreError>> {
        Box::pin(async move {
            let result = self.begin(name, required);
            self.wait().await;
            result?;
            action(&mut lock(&self.state))
        })
    }

    fn unsupported<'a, T: 'a>(&'a self, name: String) -> BoxFut<'a, Result<T, CoreError>> {
        self.call(name, Capabilities::empty(), |_| {
            Err(CoreError::new(ErrorCode::Unsupported, "no prepared reply"))
        })
    }

    fn snapshot(&self, since: Option<SyncCursor>) -> Result<(SyncCursor, Vec<Change>), CoreError> {
        let state = lock(&self.state);
        let after = since
            .map(|cursor| {
                cursor
                    .0
                    .parse::<u64>()
                    .ok()
                    .filter(|&revision| revision <= state.revision)
                    .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "invalid scan cursor"))
            })
            .transpose()?;
        let rows = state
            .rows
            .iter()
            .filter(|(_, (revision, track))| after.map_or(track.is_some(), |last| *revision > last))
            .map(|(id, (_, row))| (id.clone(), row.clone()))
            .collect();
        Ok((SyncCursor(state.revision.to_string()), rows))
    }
}

impl MediaProvider for FakeProvider {
    fn source(&self) -> SourceId {
        self.source
    }
    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }
    fn capabilities(&self) -> Capabilities {
        self.flags
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        self.call("health".into(), Capabilities::empty(), |_| {
            Ok(Health {
                latency_ms: self
                    .time
                    .as_ref()
                    .map_or(0, |(_, ms)| u32::try_from(*ms).unwrap_or(u32::MAX)),
                server_name: "Test library".into(),
                server_version: None,
                capabilities: self.flags,
                warning: None,
            })
        })
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            self.begin("scan".into(), Capabilities::INDEXABLE)?;
            // Freeze the rows and cursor together. A write during batch delivery goes into the next scan.
            if sink.cancelled() {
                return Err(CoreError::new(ErrorCode::Cancelled, "scan cancelled"));
            }
            let (cursor, rows) = self.snapshot(since)?;
            let total = u32::try_from(rows.len()).unwrap_or(u32::MAX);
            let mut rows = rows.into_iter();
            while rows.len() != 0 {
                self.wait().await;
                if sink.cancelled() {
                    return Err(CoreError::new(ErrorCode::Cancelled, "scan cancelled"));
                }
                let mut batch = ScanBatch {
                    total: Some(total),
                    ..Default::default()
                };
                for (item, track) in rows.by_ref().take(500) {
                    if let Some(track) = track {
                        batch.upserts.push(track);
                    } else {
                        batch.removed.push(item);
                    }
                }
                batch.done = total.saturating_sub(rows.len() as u32);
                sink.batch(batch).await?;
                if rows.len() != 0 && sink.cancelled() {
                    return Err(CoreError::new(ErrorCode::Cancelled, "scan cancelled"));
                }
            }
            Ok(cursor)
        })
    }

    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.call(format!("resolve {item}"), Capabilities::empty(), move |state| {
            let (_, track) = state.rows.get(item).ok_or_else(missing)?;
            let track = track.as_ref().ok_or_else(missing)?;
            Ok(StreamSource::File {
                path: track.path.clone().unwrap_or_else(|| item.to_owned()),
            })
        })
    }

    fn set_liked<'a>(&'a self, item: &'a str, liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
        self.call(format!("set_liked {item} {liked}"), Capabilities::LIKES, move |state| {
            state.edit(item, |track| track.liked = Some(liked))
        })
    }

    fn set_rating<'a>(&'a self, item: &'a str, rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        self.call(
            format!("set_rating {item} {rating:?}"),
            Capabilities::RATINGS,
            move |state| state.edit(item, |track| track.rating = Some(rating.unwrap_or(0))),
        )
    }
    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        self.call(format!("search {limit}"), Capabilities::LIVE_SEARCH, move |state| {
            let query = query.to_lowercase();
            Ok(state
                .rows
                .values()
                .filter_map(|(_, row)| row.as_ref())
                .filter(|row| row.title.to_lowercase().contains(&query))
                .take(limit as usize)
                .cloned()
                .collect())
        })
    }

    fn cover<'a>(&'a self, _: &'a str, px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        self.unsupported(format!("cover {px}"))
    }
    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        self.unsupported(format!("lyrics {item}"))
    }
    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        self.unsupported("playlists".into())
    }
    fn write_playlist<'a>(&'a self, _: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        self.unsupported("write_playlist".into())
    }
    fn report<'a>(&'a self, event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
        self.unsupported(format!("report {}", event.item))
    }
    fn similar<'a>(&'a self, item: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        self.unsupported(format!("similar {item} {limit}"))
    }
}

pub struct FakeProviders(Vec<Arc<dyn MediaProvider>>);

impl FakeProviders {
    pub fn new(providers: Vec<Arc<dyn MediaProvider>>) -> Self {
        Self(providers)
    }
}

impl Providers for FakeProviders {
    fn get(&self, id: SourceId) -> Option<Arc<dyn MediaProvider>> {
        self.0.iter().find(|p| p.source() == id).cloned()
    }
    fn enabled(&self) -> Vec<Arc<dyn MediaProvider>> {
        self.0.clone()
    }
}

#[derive(Default)]
pub struct FakeSink {
    batches: Vec<ScanBatch>,
    stamps: BTreeMap<String, Stamp>,
    seen: Vec<String>,
    pending_removals: Vec<String>,
    cancel_at: Option<usize>,
}

impl FakeSink {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel_after(mut self, batches: usize) -> Self {
        self.cancel_at = Some(batches);
        self
    }
    pub fn batches(&self) -> &[ScanBatch] {
        &self.batches
    }
    pub fn seen(&self) -> &[String] {
        &self.seen
    }
}

impl ScanSink for FakeSink {
    fn batch(&mut self, batch: ScanBatch) -> BoxFut<'_, Result<(), CoreError>> {
        for row in &batch.upserts {
            self.stamps.insert(
                row.item.clone(),
                Stamp {
                    size_bytes: row.size_bytes,
                    modified_at: row.modified_at,
                },
            );
        }
        // A cancelled scan can add rows, but must never hide an existing track.
        // The first batch of a retry discards the abandoned removal list.
        if batch.done as usize == batch.upserts.len() + batch.removed.len() {
            self.pending_removals.clear();
        }
        self.pending_removals.extend(batch.removed.iter().cloned());
        if batch.total == Some(batch.done) {
            for item in self.pending_removals.drain(..) {
                self.stamps.remove(&item);
            }
        }
        self.batches.push(batch);
        now(Ok(()))
    }
    fn known(&mut self) -> BoxFut<'_, Result<BTreeMap<String, Stamp>, CoreError>> {
        now(Ok(self.stamps.clone()))
    }
    fn unchanged(&mut self, items: Vec<String>) -> BoxFut<'_, Result<(), CoreError>> {
        self.seen.extend(items);
        now(Ok(()))
    }
    fn cancelled(&self) -> bool {
        self.cancel_at.is_some_and(|n| self.batches.len() >= n)
    }
}
