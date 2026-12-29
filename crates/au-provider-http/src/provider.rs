//! Shared provider interface for ASP v1.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, PlaybackReport, PlaylistWrite, RemotePlaylist, RemoteTrack, ScanSink,
    SimilarItem, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::BoxFut;
use au_net::http::Method;
use serde_json::json;

use crate::HttpPluginProvider;

impl MediaProvider for HttpPluginProvider {
    fn source(&self) -> SourceId {
        self.client.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::HttpPlugin
    }

    fn capabilities(&self) -> Capabilities {
        self.caps
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(self.check_health())
    }

    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(self.changes(since, sink))
    }

    fn resolve<'a>(&'a self, item: &'a str, request: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(self.stream_source(item, request))
    }

    fn search<'a>(&'a self, query: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<RemoteTrack>, CoreError>> {
        Box::pin(async move {
            Ok(self
                .search_hits(query, limit, true)
                .await?
                .into_iter()
                .map(|hit| hit.track)
                .collect())
        })
    }

    fn search_live<'a>(
        &'a self,
        query: &'a str,
        limit: u32,
    ) -> BoxFut<'a, Result<Vec<au_contracts::engine::LiveHit>, CoreError>> {
        Box::pin(self.search_hits(query, limit, false))
    }

    fn cover<'a>(&'a self, key: &'a str, _px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(self.client.cover(key))
    }

    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        Box::pin(self.raw_lyrics(item))
    }

    fn set_liked<'a>(&'a self, item: &'a str, liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            self.require(Capabilities::LIKES)?;
            let method = if liked { Method::Put } else { Method::Delete };
            let req = self.client.request(method, &["likes", item])?;
            self.client.acknowledge(req).await
        })
    }

    fn set_rating<'a>(&'a self, _item: &'a str, _rating: Option<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move { Err(self.unsupported()) })
    }

    fn playlists(&self) -> BoxFut<'_, Result<Vec<RemotePlaylist>, CoreError>> {
        Box::pin(self.read_playlists())
    }

    fn write_playlist<'a>(&'a self, op: &'a PlaylistWrite) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
        Box::pin(self.change_playlist(op))
    }

    fn report<'a>(&'a self, event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            self.require(Capabilities::REPORT)?;
            self.client.check_id(&event.item)?;
            let mut req = self.client.request(Method::Post, &["report"])?;
            // Only the app emits Scrobble. An update or stop is never converted to one.
            self.client.body(
                &mut req,
                &json!({
                    "id": event.item,
                    "state": event.state,
                    "positionMs": event.position_ms,
                    "startedAt": event.started_at,
                }),
            )?;
            self.client.acknowledge(req).await
        })
    }

    fn similar<'a>(&'a self, item: &'a str, limit: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        Box::pin(self.similar_items(item, limit))
    }
}
