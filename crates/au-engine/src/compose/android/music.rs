//! In-place audio. The platform enumerates documents, while ingest still owns
//! persistence, missing versions, queue identity and scan progress.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::Platform;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, RemoteTrack, ScanBatch, ScanSink, SourceKind, Stamp, StreamRequest,
    StreamSource, SyncCursor,
};
use au_contracts::rt::BoxFut;
use tokio::sync::mpsc;

const DEVICE: &str = "content://media/external/audio/media";

/// Blocking Android calls. The provider always invokes these on the blocking pool.
pub trait AndroidMedia: Platform {
    fn scan_music(&self, roots: Vec<String>, rows: MusicRows) -> Result<(), CoreError>;
    fn music_cover(&self, uri: String) -> Option<Vec<u8>>;
}

struct Page {
    tracks: Vec<RemoteTrack>,
    unchanged: Vec<String>,
}

/// One small page may wait while the database is busy. Dropping the receiver
/// on cancellation also wakes a blocked Android producer.
pub struct MusicRows {
    known: Arc<Mutex<BTreeMap<String, Stamp>>>,
    send: mpsc::Sender<Page>,
}

impl MusicRows {
    pub fn cancelled(&self) -> bool {
        self.send.is_closed()
    }

    pub fn unchanged(&self, uri: &str, size: i64, modified: i64) -> bool {
        size > 0
            && modified > 0
            && self.known.lock().unwrap_or_else(PoisonError::into_inner).get(uri)
                == Some(&Stamp {
                    size_bytes: Some(size as u64),
                    modified_at: Some(modified),
                })
    }

    pub fn batch(&self, tracks: Vec<RemoteTrack>, unchanged: Vec<String>) -> bool {
        tracks.len() + unchanged.len() <= 500 && self.send.blocking_send(Page { tracks, unchanged }).is_ok()
    }
}

struct Music {
    id: SourceId,
    name: String,
    roots: Vec<String>,
    device: Arc<dyn AndroidMedia>,
}

fn segment(value: &str) -> bool {
    !matches!(value, "" | "." | "..") && !value.contains(['/', '\\', '?', '#', '\0'])
}

fn tree(uri: &str) -> bool {
    uri.strip_prefix("content://")
        .and_then(|rest| rest.split_once("/tree/"))
        .is_some_and(|(authority, root)| segment(authority) && segment(root))
}

pub(super) fn provider(
    id: SourceId,
    name: String,
    roots: Vec<String>,
    device: Arc<dyn AndroidMedia>,
) -> Result<Arc<dyn MediaProvider>, CoreError> {
    let device_audio = roots.len() == 1 && roots[0] == DEVICE;
    if roots.is_empty() || !(device_audio || roots.iter().all(|root| tree(root))) {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "invalid Android music selection",
        ));
    }
    Ok(Arc::new(Music {
        id,
        name,
        roots,
        device,
    }))
}

impl Music {
    // Check saved queue items and artwork requests against the *current*
    // selection. Never turn an arbitrary string into a File stream.
    fn accepts(&self, uri: &str) -> bool {
        if self.roots[0] == DEVICE {
            return uri
                .strip_prefix("content://media/")
                .and_then(|rest| rest.split_once("/audio/media/"))
                .is_some_and(|(volume, id)| segment(volume) && id.parse::<u64>().is_ok());
        }
        self.roots.iter().any(|root| {
            uri.strip_prefix(root.as_str())
                .and_then(|tail| tail.strip_prefix("/document/"))
                .is_some_and(segment)
        })
    }

    async fn index(&self, incremental: bool, sink: &mut dyn ScanSink) -> Result<SyncCursor, CoreError> {
        // An initial/full scan already has ingest's own unseen set.
        let known = if incremental {
            sink.known().await?
        } else {
            BTreeMap::new()
        };
        let unseen = Arc::new(Mutex::new(known));
        let (send, mut pages) = mpsc::channel(1);
        let rows = MusicRows {
            known: unseen.clone(),
            send,
        };
        let device = self.device.clone();
        let roots = self.roots.clone();
        let scan = tokio::task::spawn_blocking(move || device.scan_music(roots, rows));
        let mut done = 0u32;
        while let Some(Page { tracks, unchanged }) = pages.recv().await {
            if sink.cancelled() {
                return Err(CoreError::new(ErrorCode::Cancelled, "music scan stopped"));
            }
            {
                let mut known = unseen.lock().unwrap_or_else(PoisonError::into_inner);
                for uri in tracks.iter().map(|t| &t.item).chain(&unchanged) {
                    if !self.accepts(uri) {
                        return Err(CoreError::new(ErrorCode::InvalidInput, "unexpected music document"));
                    }
                    known.remove(uri);
                }
            }
            done = done.saturating_add((tracks.len() + unchanged.len()) as u32);
            if !unchanged.is_empty() {
                sink.unchanged(unchanged).await?;
            }
            sink.batch(ScanBatch {
                upserts: tracks,
                done,
                ..Default::default()
            })
            .await?;
        }
        // A denied grant, incomplete cursor or failed callback must never
        // convert the unvisited remainder of the library to missing tracks.
        scan.await
            .map_err(|_| CoreError::new(ErrorCode::Internal, "music scan interrupted"))??;
        let missing = std::mem::take(&mut *unseen.lock().unwrap_or_else(PoisonError::into_inner));
        let mut items = missing.into_keys();
        while items.len() != 0 {
            let removed = items.by_ref().take(500).collect();
            sink.batch(ScanBatch {
                removed,
                done,
                ..Default::default()
            })
            .await?;
        }
        Ok(SyncCursor("android".into()))
    }
}

impl MediaProvider for Music {
    fn source(&self) -> SourceId {
        self.id
    }
    fn kind(&self) -> SourceKind {
        SourceKind::Local
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::INDEXABLE
    }
    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(async move {
            Ok(Health {
                latency_ms: 0,
                server_name: self.name.clone(),
                server_version: None,
                capabilities: self.capabilities(),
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
            self.index(since.is_some(), sink)
                .await
                .map_err(|e| e.from_source(self.id))
        })
    }
    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        Box::pin(async move {
            if !self.accepts(item) {
                return Err(CoreError::new(ErrorCode::NotFound, "unknown audio document").from_source(self.id));
            }
            Ok(StreamSource::File { path: item.to_owned() })
        })
    }
    fn cover<'a>(&'a self, key: &'a str, _: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async move {
            let missing = || CoreError::new(ErrorCode::NotFound, "no embedded cover").from_source(self.id);
            if !self.accepts(key) {
                return Err(missing());
            }
            let device = self.device.clone();
            let uri = key.to_owned();
            tokio::task::spawn_blocking(move || device.music_cover(uri))
                .await
                .ok()
                .flatten()
                .ok_or_else(missing)
        })
    }
}
