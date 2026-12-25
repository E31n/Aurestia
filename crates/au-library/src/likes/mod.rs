//! Likes and ratings between the app and its servers.
//!
//! Share one instance (or its clones) between the engine and all scans.
//! Keep the handle from [`LikeSync::start`] until shutdown. Hold [`LikeSync::edit`]
//! across local outgoing/set_state, then [`LikeSync::wake`] after commit and
//! whenever a source comes back. Scans wake the worker themselves.

mod lane;

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::library::{LikeHook, Outgoing, StateField};
use au_contracts::provider::{Capabilities, Providers};
use au_contracts::rt::{BoxFut, Runtime};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use au_store::outbox::OutboxRepo;
use au_store::state::{CompareRow, StateRepo};
use tokio::sync::{Mutex, MutexGuard, Notify};

pub use self::lane::SyncReport;

#[derive(Clone)]
pub struct LikeSync {
    library: LibraryRepo,
    state: StateRepo,
    outbox: OutboxRepo,
    providers: Arc<dyn Providers>,
    rt: Arc<dyn Runtime>,
    edits: Arc<Mutex<()>>,
    flights: Arc<lane::Flights>,
    wakeup: Arc<Notify>,
}

impl LikeSync {
    pub fn new(db: Db, providers: Arc<dyn Providers>, rt: Arc<dyn Runtime>) -> Self {
        Self {
            library: LibraryRepo::new(db.clone()),
            state: StateRepo::new(db.clone()),
            outbox: OutboxRepo::new(db),
            providers,
            rt,
            edits: Arc::default(),
            flights: Arc::default(),
            wakeup: Arc::new(Notify::new()),
        }
    }

    /// Keep the comparison and its write together with respect to local edits
    /// and other scans. No network request holds this lock.
    pub async fn edit(&self) -> MutexGuard<'_, ()> {
        self.edits.lock().await
    }

    fn supports(&self, source: SourceId, field: StateField) -> bool {
        let flag = match field {
            StateField::Liked { .. } => Capabilities::LIKES,
            StateField::Rating { .. } => Capabilities::RATINGS,
            _ => return false,
        };
        self.providers
            .get(source)
            .is_some_and(|p| p.capabilities().contains(flag))
    }

    async fn compare(&self, source: SourceId, mut items: Vec<String>, began_at: UnixMs) -> Result<bool, CoreError> {
        items.sort_unstable();
        items.dedup();
        let _edit = self.edit().await;
        let rows = self.state.to_compare(source, items).await?;
        let mut save = true;
        let mut changed = BTreeMap::new();
        for mut row in rows {
            if !self.supports(source, row.seen) {
                continue;
            }
            // Which rows were waiting is fixed at the start of comparison.
            // The app value, however, follows earlier versions in this scan.
            if let Some(&app) = changed.get(&(row.track, row.kind)) {
                row.app = app;
            }
            for retry in 0..=3 {
                if retry > 0 {
                    let fresh = self.state.to_compare(source, vec![row.item.clone()]).await?;
                    let Some(current) = fresh
                        .into_iter()
                        .find(|r| r.kind == row.kind && r.version == row.version)
                    else {
                        save = false;
                        break;
                    };
                    row = current;
                }
                if row.waiting || row.base_at.is_some_and(|at| at >= began_at) {
                    save = false;
                    break;
                }
                match self.reconcile(&row).await {
                    Ok(taken) => {
                        if taken {
                            changed.insert((row.track, row.kind), row.seen);
                        }
                        break;
                    }
                    Err(error) if error.code == ErrorCode::Conflict && retry < 3 => continue,
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(save)
    }

    /// Returns whether the server supplied a change to the track.
    async fn reconcile(&self, row: &CompareRow) -> Result<bool, CoreError> {
        let at = self.rt.unix_ms();
        let take = match row.base {
            None if row.app == row.seen => {
                // Record agreement even on an initial false or zero. Otherwise
                // a later change back to that value looks like first contact.
                self.state.take(row.version, row.seen, Vec::new(), at).await?;
                return Ok(false);
            }
            None => matches!(
                row.app,
                StateField::Liked { on: false } | StateField::Rating { stars: None }
            ),
            Some(base) => row.seen != base,
        };
        if take {
            let out = self.outgoing(row.track, row.seen).await?;
            // take validates the versions and excludes the one we heard from.
            self.state.take(row.version, row.seen, out, at).await?;
            self.wake();
        } else if row.app != row.seen {
            // On first contact the local like (or nonempty rating) wins.
            // Agreement is recorded only once the server accepts the write.
            let out = Outgoing {
                source: row.source,
                version: row.version,
                item: row.item.clone(),
                field: row.app,
            };
            self.state.set_state(vec![row.track], row.app, vec![out], at).await?;
            self.wake();
        }
        Ok(take)
    }
}

impl LikeHook for LikeSync {
    fn outgoing(&self, track: TrackId, field: StateField) -> BoxFut<'_, Result<Vec<Outgoing>, CoreError>> {
        Box::pin(async move {
            let track = self.library.track(track).await?;
            Ok(track
                .versions
                .into_iter()
                .filter(|v| self.supports(v.source, field))
                .map(|v| Outgoing {
                    version: v.id,
                    source: v.source,
                    item: v.item,
                    field,
                })
                .collect())
        })
    }

    fn scanned(&self, source: SourceId, items: Vec<String>, began_at: UnixMs) -> BoxFut<'_, Result<bool, CoreError>> {
        Box::pin(self.compare(source, items, began_at))
    }

    fn change<'a>(&'a self, save: BoxFut<'a, Result<(), CoreError>>) -> BoxFut<'a, Result<(), CoreError>> {
        Box::pin(async move {
            let edit = self.edit().await;
            save.await?;
            drop(edit);
            self.wake();
            Ok(())
        })
    }
}
