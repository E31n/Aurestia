//! Pauses a scan between batches while audio is loading.

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaybackReport, PlaylistWrite, RemotePlaylist, RemoteTrack, ScanBatch,
    ScanSink, SimilarItem, SourceKind, Stamp, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::BoxFut;
use tokio::sync::{Notify, watch};

use crate::ingest::CancelToken;

/// A provider whose [`ScanSink`] waits for audio to finish loading before every batch. All other calls go straight
/// through to the wrapped provider.
pub(super) struct PausingProvider<'a> {
    pub(super) inner: &'a dyn MediaProvider,
    pub(super) loading: watch::Receiver<bool>,
    pub(super) cancel: CancelToken,
    pub(super) wake: Arc<Notify>,
}

impl MediaProvider for PausingProvider<'_> {
    fn source(&self) -> SourceId {
        self.inner.source()
    }

    fn kind(&self) -> SourceKind {
        self.inner.kind()
    }

    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        self.inner.health()
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move {
            let mut gated = PausingSink {
                inner: sink,
                loading: self.loading.clone(),
                cancel: self.cancel.clone(),
                wake: self.wake.clone(),
            };
            self.inner.scan(since, &mut gated).await
        })
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.inner.resolve(item, request)
    }

    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        self.inner.search(query, limit)
    }

    fn cover<'a>(&'a self, key: &'a str, px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        self.inner.cover(key, px)
    }

    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        self.inner.lyrics(item)
    }

    fn set_liked<'a>(&'a self, item: &'a str, liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
        self.inner.set_liked(item, liked)
    }

    fn set_rating<'a>(&'a self, item: &'a str, rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        self.inner.set_rating(item, rating)
    }

    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        self.inner.playlists()
    }

    fn write_playlist<'a>(&'a self, op: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        self.inner.write_playlist(op)
    }

    fn report<'a>(&'a self, event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
        self.inner.report(event)
    }

    fn similar<'a>(&'a self, item: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        self.inner.similar(item, limit)
    }
}

struct PausingSink<'a> {
    inner: &'a mut dyn ScanSink,
    loading: watch::Receiver<bool>,
    cancel: CancelToken,
    wake: Arc<Notify>,
}

impl PausingSink<'_> {
    async fn wait_for_turn(&mut self) -> Result<(), CoreError> {
        loop {
            if self.cancel.cancelled() {
                return Err(cancelled());
            }
            if !*self.loading.borrow_and_update() {
                return Ok(());
            }
            let loading = &mut self.loading;
            let wake = &self.wake;
            tokio::select! {
                changed = loading.changed() => {
                    if changed.is_err() {
                        return Err(cancelled());
                    }
                }
                () = wake.notified() => {}
            }
        }
    }
}

impl ScanSink for PausingSink<'_> {
    fn batch(&mut self, batch: ScanBatch) -> BoxFut<'_, Result<(), CoreError>> {
        Box::pin(async move {
            self.wait_for_turn().await?;
            self.inner.batch(batch).await
        })
    }

    fn known(&mut self) -> BoxFut<'_, Result<BTreeMap<String, Stamp>, CoreError>> {
        Box::pin(async move { self.inner.known().await })
    }

    fn unchanged(&mut self, items: Vec<String>) -> BoxFut<'_, Result<(), CoreError>> {
        Box::pin(async move { self.inner.unchanged(items).await })
    }

    fn cancelled(&self) -> bool {
        self.cancel.cancelled() || self.inner.cancelled()
    }
}

fn cancelled() -> CoreError {
    CoreError::new(ErrorCode::Cancelled, "scan cancelled")
}
