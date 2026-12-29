//! Restores the providers before starting sync. One listener serializes source edits with
//! restoration and scan notifications. Queries run independently, even during a slow scan.

pub(crate) mod backup;
mod config;
mod edit;
mod queries;
mod work;

use std::sync::{Arc, OnceLock};

use au_contracts::engine::{PlayStatus, SourceIntent, SourceState, SourceStatus};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::Network;
use au_contracts::provider::{Capabilities, MediaProvider, Providers, SourceConfig, SourceKind};
use au_contracts::rt::TaskHandle;
use au_library::sync::SyncWorker;
use au_store::sources::{SourceRepo, StoredSource};
use tokio::sync::{mpsc, oneshot};

pub(crate) use self::queries::answer;
use self::work::{Active, ForSync};
use crate::handlers::playback;
use crate::spine::{EngineCx, Event, Hold, unfilled};

#[derive(Default)]
struct Inbox(OnceLock<mpsc::UnboundedSender<Message>>);

#[cfg(not(target_family = "wasm"))]
pub(crate) enum PluginEdit {
    Connect {
        id: String,
        run: u64,
        name: String,
        base: String,
        token: au_contracts::platform::Secret,
    },
    Reconcile,
}

enum Message {
    #[cfg(not(target_family = "wasm"))]
    Plugin(PluginEdit, oneshot::Sender<Result<(), CoreError>>),
    Edit(Box<SourceIntent>, oneshot::Sender<Result<(), CoreError>>),
    Restore(backup::Preferences, oneshot::Sender<Result<(), CoreError>>),
    Finished(SourceId),
    Folder(SourceId),
    Ready(SourceId),
    Focus,
}

impl EngineCx {
    /// Forward each batch from the local folder watcher in compose.
    pub fn folder_changed(&self, source: SourceId) {
        if let Some(to) = self.state::<Inbox>().0.get() {
            let _ = to.send(Message::Folder(source));
        }
    }

    /// A source that had to be asked first knows now what it can do.
    pub fn source_ready(&self, source: SourceId) {
        if let Some(to) = self.state::<Inbox>().0.get() {
            let _ = to.send(Message::Ready(source));
        }
    }

    /// Forward a window gaining focus. Sync decides which servers are due.
    pub fn focused(&self) {
        if let Some(to) = self.state::<Inbox>().0.get() {
            let _ = to.send(Message::Focus);
        }
    }
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = cx.db().ok()?.clone();
    if cx.factories.is_empty() {
        return None;
    }
    let (to, from) = mpsc::unbounded_channel();
    cx.state::<Inbox>().0.set(to.clone()).ok()?;
    let sync = ForSync {
        active: cx.state::<Active>(),
        providers: cx.providers.clone(),
        messages: to,
    };
    let hold = cx.hold();
    let owner = cx.clone();
    Some(cx.spawn(async move {
        let repo = SourceRepo::new(db.clone());
        match repo.list().await {
            Ok(rows) => {
                for row in rows {
                    restore(&owner, row).await;
                }
            }
            Err(error) => owner.report(&config::safe(error)),
        }
        let worker = SyncWorker::new(
            db,
            owner.rt.clone(),
            Arc::new(sync),
            owner.hooks.reading.clone(),
            owner.hooks.likes.clone(),
        );
        listen(&owner, &repo, &worker, from, hold).await;
    }))
}

pub(crate) async fn handle(cx: &EngineCx, intent: SourceIntent) -> Result<(), CoreError> {
    // Not through the inbox: a plugin adds and switches its own source on the way.
    if let SourceIntent::Plugin { change } = intent {
        return match &cx.hooks.plugins {
            Some(plugins) => plugins.change(cx, change).await,
            None => unfilled(),
        };
    }
    enqueue(cx, |done| Message::Edit(Box::new(intent), done)).await
}

#[cfg(not(target_family = "wasm"))]
pub(crate) async fn plugin_edit(cx: &EngineCx, edit: PluginEdit) -> Result<(), CoreError> {
    enqueue(cx, |done| Message::Plugin(edit, done)).await
}

async fn enqueue(
    cx: &EngineCx,
    make: impl FnOnce(oneshot::Sender<Result<(), CoreError>>) -> Message,
) -> Result<(), CoreError> {
    let inbox = cx.state::<Inbox>();
    let Some(to) = inbox.0.get() else { return unfilled() };
    let stopped = || CoreError::new(ErrorCode::Cancelled, "source manager stopped");
    let (done, result) = oneshot::channel();
    to.send(make(done)).map_err(|_| stopped())?;
    result.await.map_err(|_| stopped())?.map_err(config::safe)
}

async fn listen(
    cx: &EngineCx,
    repo: &SourceRepo,
    worker: &SyncWorker,
    mut messages: mpsc::UnboundedReceiver<Message>,
    hold: Hold,
) {
    let mut states = worker.states();
    let mut network = cx.platform.network();
    let mut offline = *network.borrow_and_update() == Network::Offline;
    let mut playback = cx.slices.playback.watch();
    let mut loading = playback.borrow_and_update().status == PlayStatus::Loading;
    let mut library = cx.slices.library.watch();
    worker.audio_loading(loading);
    publish_states(cx, &states.borrow_and_update());
    drop(hold);
    loop {
        tokio::select! {
            () = cx.stopping() => return,
            Ok(()) = states.changed() => publish_states(cx, &states.borrow_and_update()),
            Ok(()) = network.changed() => {
                let now = *network.borrow_and_update() == Network::Offline;
                if offline && !now {
                    worker.network_back();
                }
                offline = now;
            }
            Ok(()) = playback.changed() => {
                let now = playback.borrow_and_update().status == PlayStatus::Loading;
                if loading != now {
                    worker.audio_loading(now);
                    loading = now;
                }
            }
            Ok(()) = library.changed() => {
                // A play or like can store a live result without a scan.
                for status in &cx.slices.sources.get().sources {
                    if status.config.enabled && status.capabilities.contains(Capabilities::LIVE_SEARCH)
                        && !status.capabilities.contains(Capabilities::INDEXABLE)
                    {
                        refresh(cx, repo, status.config.id).await;
                    }
                }
            }
            Some(message) = messages.recv() => match message {
                #[cfg(not(target_family = "wasm"))]
                Message::Plugin(change, done) => {
                    let _ = done.send(edit::plugin(cx, repo, worker, change).await);
                }
                Message::Edit(intent, done) => {
                    let _ = done.send(edit::handle(cx, repo, worker, *intent).await);
                }
                Message::Restore(plan, done) => {
                    let _ = done.send(backup::apply(cx, plan).await);
                }
                Message::Focus => worker.focused(),
                Message::Folder(id) => {
                    if cx.providers.get(id).is_some() {
                        worker.folder_changed(id);
                    }
                }
                Message::Ready(source) => refresh(cx, repo, source).await,
                Message::Finished(source) => {
                    if cx.providers.get(source).is_some() {
                        refresh(cx, repo, source).await;
                        cx.emit(Event::ScanFinished { source });
                    }
                }
            }
        }
    }
}

fn publish_states(cx: &EngineCx, states: &[(SourceId, SourceState)]) {
    let mut changed = false;
    cx.slices.sources.update(|slice| {
        for status in &mut slice.sources {
            let id = status.config.id;
            if !status.config.enabled || cx.providers.get(id).is_none() {
                continue;
            }
            if let Some((_, state)) = states.iter().find(|(source, _)| *source == id) {
                changed |= matches!(status.state, SourceState::Offline) != matches!(state, SourceState::Offline);
                status.state = match state {
                    SourceState::Failed { error } => SourceState::Failed {
                        error: config::safe(error.clone()),
                    },
                    state => state.clone(),
                };
            }
        }
    });
    if changed {
        playback::look_again(cx);
    }
}

async fn refresh(cx: &EngineCx, repo: &SourceRepo, id: SourceId) {
    match repo.get(id).await {
        Ok(row) => {
            let capabilities = cx.providers.get(id).map(|p| p.capabilities());
            cx.slices.sources.update(|slice| {
                if let Some(status) = slice.sources.iter_mut().find(|s| s.config.id == id) {
                    status.tracks = row.tracks;
                    status.last_sync_at = row.last_sync_at;
                    if let Some(current) = capabilities {
                        status.capabilities = current;
                    }
                }
            });
        }
        Err(error) if error.code == ErrorCode::NotFound => {}
        Err(error) => cx.report(&config::safe(error)),
    }
}

async fn saved_provider(cx: &EngineCx, cfg: &SourceConfig) -> Result<Arc<dyn MediaProvider>, CoreError> {
    let secret = if cfg.kind == SourceKind::Local {
        None
    } else {
        cx.platform.secrets().get(&config::key(cfg.id)).await?
    };
    config::build(cx, cfg, secret)
}

async fn restore(cx: &EngineCx, mut row: StoredSource) {
    if let Err(error) = config::clean(&mut row.config) {
        // Keep a malformed entry removable without publishing its untrusted address or options.
        row.config.base_url = None;
        row.config.options = serde_json::Value::Null;
        return publish(cx, row, None, failure(error));
    }
    if !row.config.enabled {
        return publish(cx, row, None, SourceState::Idle);
    }
    match saved_provider(cx, &row.config).await {
        Ok(provider) => publish(cx, row, Some(provider), SourceState::Idle),
        Err(error) => publish(cx, row, None, failure(error)),
    }
}

fn failure(error: CoreError) -> SourceState {
    match error.code {
        ErrorCode::Unauthorized => SourceState::NeedsLogin,
        ErrorCode::Offline => SourceState::Offline,
        _ => SourceState::Failed {
            error: config::safe(error),
        },
    }
}

fn publish(cx: &EngineCx, row: StoredSource, provider: Option<Arc<dyn MediaProvider>>, state: SourceState) {
    let id = row.config.id;
    let capabilities = provider.as_ref().map(|p| p.capabilities()).unwrap_or_default();
    if let Some(provider) = provider {
        cx.providers.put(provider);
        cx.state::<Active>().open(id);
    }
    let status = SourceStatus {
        config: row.config,
        tracks: row.tracks,
        last_sync_at: row.last_sync_at,
        state,
        capabilities,
    };
    cx.slices.sources.update(|slice| {
        if let Some(existing) = slice.sources.iter_mut().find(|s| s.config.id == id) {
            *existing = status;
        } else {
            slice.sources.push(status);
        }
    });
}
