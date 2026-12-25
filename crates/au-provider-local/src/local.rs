//! The local folder source.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanSink, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};

use crate::paths::{self, PreparedRoot};
use crate::{lock, scan, watch};

/// One folder of a local source. `id` stays the same when the user points it at another folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Root {
    pub id: String,
    pub path: PathBuf,
}

pub struct LocalProvider {
    id: SourceId,
    roots: Vec<PreparedRoot>,
    rt: Arc<dyn Runtime>,
    /// Only gives single files, and is never read as a whole.
    opened: bool,
    watch_state: Mutex<watch::WatchState>,
}

impl LocalProvider {
    pub fn new(id: SourceId, roots: Vec<Root>, rt: Arc<dyn Runtime>) -> Self {
        Self::build(id, roots, rt, false)
    }

    fn build(id: SourceId, roots: Vec<Root>, rt: Arc<dyn Runtime>, opened: bool) -> Self {
        let roots = roots
            .iter()
            .map(|root| paths::prepare_root(&root.id, &root.path))
            .collect();
        Self {
            id,
            roots,
            rt,
            opened,
            watch_state: Mutex::new(watch::WatchState::new()),
        }
    }

    /// For files that were opened one by one. Nobody asked for the rest of their folders.
    pub fn opened(id: SourceId, roots: Vec<Root>, rt: Arc<dyn Runtime>) -> Self {
        Self::build(id, roots, rt, true)
    }

    /// Batches of changed paths, collected for two seconds after the last change.
    pub fn watch(&self) -> tokio::sync::mpsc::Receiver<Vec<PathBuf>> {
        let mut state = lock(&self.watch_state);
        watch::start(&self.roots, &self.rt, &mut state)
    }
}

impl Drop for LocalProvider {
    fn drop(&mut self) {
        lock(&self.watch_state).stop();
    }
}

impl MediaProvider for LocalProvider {
    fn source(&self) -> SourceId {
        self.id
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }

    fn capabilities(&self) -> Capabilities {
        if self.opened {
            return Capabilities::LYRICS;
        }
        Capabilities::INDEXABLE | Capabilities::CHANGE_FEED | Capabilities::LYRICS
    }

    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move {
            Ok(Health {
                latency_ms: 0,
                server_name: "Local folders".into(),
                server_version: None,
                capabilities: self.capabilities(),
                warning: None,
            })
        })
    }

    fn scan<'a>(
        &'a self,
        _since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(async move { scan::run(self.id, &self.roots, sink).await })
    }

    fn resolve<'a>(
        &'a self,
        item: &'a str,
        _request: &'a StreamRequest,
    ) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move {
            let path = paths::item_path(&self.roots, item)
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "unknown item").from_source(self.id))?;
            Ok(StreamSource::File {
                path: path.to_string_lossy().into_owned(),
            })
        })
    }

    fn cover<'a>(&'a self, key: &'a str, _px: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move {
            let path = paths::item_path(&self.roots, key)
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "unknown cover").from_source(self.id))?;
            match au_meta::cover::read_cover(&path) {
                Ok(Some(image)) => Ok(image.data),
                Ok(None) => Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(self.id)),
                Err(error) => Err(error.from_source(self.id)),
            }
        })
    }

    fn lyrics<'a>(&'a self, item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
        Box::pin(async move {
            let path = paths::item_path(&self.roots, item)
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "unknown item").from_source(self.id))?;
            let mut lyrics = match au_meta::read::read_file(&path) {
                Ok(meta) => meta.embedded_lyrics,
                Err(_) => Vec::new(),
            };
            lyrics.extend(au_meta::sidecar::find_sidecars(&path));
            Ok(lyrics)
        })
    }
}
