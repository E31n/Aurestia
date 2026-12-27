//! Playlists between app and servers.
//!
//! Share one worker (or its clones) per database. Hold [`PlaylistSync::edit`]
//! around local edits, release it before [`PlaylistSync::push`]. Call
//! [`PlaylistSync::pull`] after a scan and [`PlaylistSync::flush`] on reconnect
//! and periodically while entries wait.

mod items;
mod lane;
mod local;
mod merge;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::SyncState;
use au_contracts::provider::{Capabilities, MediaProvider, Providers, RemotePlaylist};
use au_contracts::rt::{BoxFut, Runtime};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use au_store::outbox::{OutboxNotice, OutboxRepo};
use au_store::playlists::PlaylistRepo;
use tokio::sync::{Mutex, MutexGuard};

use self::items::Index;
use self::local::Local;
pub use self::merge::{Conflict, Merge, merge};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    KeepMine,
    TakeTheirs,
}

/// Per-list outcomes let the handler display notices without blocking the
/// other playlists when one server is offline.
#[derive(Debug, Default)]
pub struct SyncReport {
    pub local_only: BTreeMap<PlaylistId, Vec<TrackId>>,
    pub conflicts: BTreeSet<PlaylistId>,
    pub failed: Vec<(PlaylistId, CoreError)>,
    /// Server keys without local playlist ids, waiting for a track scan.
    pub deferred: Vec<String>,
    pub dropped: Vec<OutboxNotice>,
}

#[derive(Clone)]
pub struct PlaylistSync {
    repo: PlaylistRepo,
    library: LibraryRepo,
    outbox: OutboxRepo,
    providers: Arc<dyn Providers>,
    rt: Arc<dyn Runtime>,
    edits: Arc<Mutex<()>>,
    network: Arc<Mutex<()>>,
}

impl PlaylistSync {
    pub fn new(db: Db, providers: Arc<dyn Providers>, rt: Arc<dyn Runtime>) -> Self {
        Self {
            repo: PlaylistRepo::new(db.clone()),
            library: LibraryRepo::new(db.clone()),
            outbox: OutboxRepo::new(db),
            providers,
            rt,
            edits: Arc::new(Mutex::new(())),
            network: Arc::new(Mutex::new(())),
        }
    }

    /// Local writers take this guard before reading ranks and keep it through
    /// their edit. A slow provider never holds it.
    pub async fn edit(&self) -> MutexGuard<'_, ()> {
        self.edits.lock().await
    }

    fn provider(&self, source: SourceId) -> Result<Arc<dyn MediaProvider>, CoreError> {
        self.providers
            .get(source)
            .ok_or_else(|| CoreError::new(ErrorCode::Offline, "playlist source is unavailable").from_source(source))
    }

    /// Whether the handler should edit this playlist directly or offer a copy.
    pub fn writable(&self, id: PlaylistId) -> BoxFut<'_, Result<bool, CoreError>> {
        Box::pin(async move {
            let local = Local::load(&self.repo, id).await?;
            let Some(source) = local.info.source else {
                return Ok(true);
            };
            Ok(local.base()?.is_none_or(|row| row.writable)
                && self
                    .provider(source)?
                    .capabilities()
                    .contains(Capabilities::PLAYLISTS_WRITE))
        })
    }

    /// Fetch a complete listing. A failed listing never implies a deletion.
    pub fn pull(&self, source: SourceId) -> BoxFut<'_, Result<SyncReport, CoreError>> {
        Box::pin(async move {
            let _network = self.network.lock().await;
            let provider = self.provider(source)?;
            let mut report = SyncReport::default();
            if !provider.capabilities().contains(Capabilities::PLAYLISTS_READ) {
                return Ok(report);
            }
            let rows = provider.playlists().await?;
            let mut remote = BTreeMap::new();
            for row in rows {
                if remote.insert(row.key.clone(), row).is_some() {
                    return Err(CoreError::new(ErrorCode::Corrupt, "duplicate remote playlist key"));
                }
            }
            let mut index = Index::default();
            if !remote.is_empty() || self.repo.list().await?.iter().any(|p| p.source == Some(source)) {
                index.load_all(&self.library, source).await?;
            }
            {
                let _edit = self.edit().await;
                let queued = self.queued().await?;
                let lists = self.repo.list().await?;
                for list in lists.into_iter().filter(|p| p.source == Some(source)) {
                    let local = Local::read(&self.repo, list).await?;
                    let Some(key) = &local.info.remote_key else {
                        // A new server playlist may still be waiting for its first push.
                        continue;
                    };
                    let row = remote.remove(key);
                    match self.apply(&local, &index, row.as_ref(), None, &mut report).await {
                        Ok(Some(_)) if !queued.contains(&local.id) => self.enqueue(local.id, source).await?,
                        Ok(_) => {}
                        Err(error) if error.code == ErrorCode::Conflict => report.failed.push((local.id, error)),
                        Err(error) => return Err(error),
                    }
                }
                for row in remote.into_values() {
                    if index.check_keys(&row.items).is_err() {
                        report.deferred.push(row.key);
                    } else {
                        self.import(source, &index, &row).await?;
                    }
                }
            }
            self.drain(&mut report).await?;
            Ok(report)
        })
    }

    /// Queue the current intent before contacting the server. Each retry reads
    /// today's list, so old payloads can never resurrect a removed occurrence.
    pub fn push(&self, id: PlaylistId) -> BoxFut<'_, Result<SyncReport, CoreError>> {
        Box::pin(async move {
            {
                let _edit = self.edit().await;
                let local = Local::load(&self.repo, id).await?;
                let Some(source) = local.info.source else {
                    return Ok(SyncReport::default());
                };
                if self.mixed_servers(&local).await? {
                    return Ok(SyncReport::default());
                }
                if local.state == SyncState::Conflict {
                    let mut report = SyncReport::default();
                    report.conflicts.insert(id);
                    return Ok(report);
                }
                self.enqueue(id, source).await?;
                self.repo.set_sync(id, SyncState::Pending, self.rt.unix_ms()).await?;
            }
            self.flush().await
        })
    }

    /// Keeping a remotely deleted playlist creates a new server copy. Only an
    /// explicit TakeTheirs authorizes deleting a locally edited copy.
    pub fn resolve(&self, id: PlaylistId, choice: Choice) -> BoxFut<'_, Result<SyncReport, CoreError>> {
        Box::pin(async move {
            let _network = self.network.lock().await;
            let before = {
                let _edit = self.edit().await;
                Local::load(&self.repo, id).await?
            };
            if before.state != SyncState::Conflict {
                return Err(CoreError::new(ErrorCode::InvalidInput, "playlist is not in conflict"));
            }
            let source = before.source()?;
            let provider = self.provider(source)?;
            let row = fetch(provider.as_ref(), before.info.remote_key.as_deref()).await?;
            let mut index = Index::local(&self.library, source, &before.tracks).await?;
            if let Some(remote) = &row {
                index.include(&self.library, source, &remote.items).await?;
            }
            let mut report = SyncReport::default();
            {
                let _edit = self.edit().await;
                if Local::load(&self.repo, id).await? != before {
                    return Err(CoreError::new(
                        ErrorCode::Conflict,
                        "playlist changed during resolution",
                    ));
                }
                if self
                    .apply(&before, &index, row.as_ref(), Some(choice), &mut report)
                    .await?
                    .is_some()
                {
                    self.enqueue(id, source).await?;
                }
            }
            self.drain(&mut report).await?;
            Ok(report)
        })
    }
}

async fn fetch(provider: &dyn MediaProvider, key: Option<&str>) -> Result<Option<RemotePlaylist>, CoreError> {
    let Some(key) = key else { return Ok(None) };
    Ok(provider.playlists().await?.into_iter().find(|row| row.key == key))
}
