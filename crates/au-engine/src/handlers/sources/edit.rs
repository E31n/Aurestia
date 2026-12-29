//! Ordered source edits. The provider registry closes before any old work is drained.

use au_contracts::engine::{NoticeLevel, SourceIntent, SourceState};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::platform::Secret;
use au_contracts::provider::{Providers, SourceConfig, SourceKind};
use au_library::sync::SyncWorker;
use au_store::library::LibraryRepo;
use au_store::sources::{SourceRepo, StoredSource};

use super::{Active, config, publish, restore, saved_provider};
use crate::handlers::playback;
use crate::spine::{EngineCx, Event, notice, unfilled};

pub(super) async fn handle(
    cx: &EngineCx,
    repo: &SourceRepo,
    worker: &SyncWorker,
    intent: SourceIntent,
) -> Result<(), CoreError> {
    match intent {
        SourceIntent::Add { config, secret } => add(cx, repo, worker, config, secret).await?,
        SourceIntent::Update { config, secret } => {
            let id = config.id;
            let credentials = secret.is_some();
            update(cx, repo, worker, config, secret).await?;
            // Only an explicit edit needs confirmation. Reconnecting a plugin also
            // refreshes its token but has no user-facing credentials form.
            if cfg!(target_os = "android") && credentials {
                let mut saved = notice(NoticeLevel::Success, "sources.credentials-saved");
                saved.args.insert("id".into(), id.0.to_string());
                cx.notice(saved);
            }
        }
        SourceIntent::Remove { id } => remove(cx, repo, worker, id).await?,
        SourceIntent::SetEnabled { id, on } => enable(cx, repo, worker, id, on).await?,
        SourceIntent::SetPriority { id, priority } => {
            let mut cfg = repo.get(id).await?.config;
            if cfg.priority != priority {
                cfg.priority = priority;
                repo.update(cfg).await?;
                cx.slices.sources.update(|slice| {
                    if let Some(status) = slice.sources.iter_mut().find(|s| s.config.id == id) {
                        status.config.priority = priority;
                    }
                });
                worker.source_switched(id);
                changed(cx, id);
            }
        }
        SourceIntent::Rescan { id, full } => {
            if cx.providers.get(id).is_some() {
                worker.request(id, full);
            }
        }
        SourceIntent::CancelScan { id } => cx.state::<Active>().cancel_scan(id),
        _ => return unfilled(),
    }
    Ok(())
}

/// Resolve the source in the same queue as add/update. A toggle that cancels a
/// plugin task cannot cancel an edit that has already reached this queue.
#[cfg(not(target_family = "wasm"))]
pub(super) async fn plugin(
    cx: &EngineCx,
    repo: &SourceRepo,
    worker: &SyncWorker,
    change: super::PluginEdit,
) -> Result<(), CoreError> {
    let Some(host) = &cx.hooks.plugins else {
        return unfilled();
    };
    let slice = cx.slices.sources.get();
    let mut managed = slice.sources.iter().filter_map(|status| {
        let config = &status.config;
        if config.kind != SourceKind::HttpPlugin {
            return None;
        }
        Some((config.options["plugin"].as_str()?, config))
    });
    match change {
        super::PluginEdit::Reconcile => {
            for (id, config) in managed {
                if config.enabled && host.current_run(id).is_none() {
                    enable(cx, repo, worker, config.id, false).await?;
                }
            }
        }
        super::PluginEdit::Connect {
            id,
            run,
            name,
            base,
            token,
        } => {
            if host.current_run(&id) != Some(run) {
                return Ok(());
            }
            if let Some((_, old)) = managed.find(|(plugin, _)| *plugin == id) {
                let mut config = old.clone();
                config.base_url = Some(base);
                update(cx, repo, worker, config, Some(token)).await?;
                if !old.enabled && host.current_run(&id) == Some(run) {
                    enable(cx, repo, worker, old.id, true).await?;
                }
            } else {
                let config = SourceConfig {
                    id: SourceId(0),
                    kind: SourceKind::HttpPlugin,
                    name,
                    enabled: true,
                    priority: 0,
                    base_url: Some(base),
                    username: None,
                    options: serde_json::json!({ "plugin": id }),
                };
                add(cx, repo, worker, config, Some(token)).await?;
            }
        }
    }
    Ok(())
}

/// The store owns id allocation. Stage the credential under the unassigned id before inserting
/// anything, then bind it to the allocated id before publishing or allowing work on the source.
async fn add(
    cx: &EngineCx,
    repo: &SourceRepo,
    worker: &SyncWorker,
    mut cfg: SourceConfig,
    secret: Option<Secret>,
) -> Result<(), CoreError> {
    let warn = config::clean(&mut cfg)?;
    if let Some(id) = same_folders(cx, &cfg) {
        // Adding a folder again means: look at it again.
        worker.request(id, false);
        return Ok(());
    }
    let secrets = cx.platform.secrets();
    let staging = config::key(SourceId(0));
    if let Some(value) = &secret {
        secrets.set(&staging, value).await?;
    }
    let added = repo.add(cfg.clone(), cx.rt.unix_ms()).await;
    if let Some(value) = &secret {
        let bound = match &added {
            Ok(id) => secrets.set(&config::key(*id), value).await,
            Err(_) => Ok(()),
        };
        let cleanup = secrets.delete(&staging).await;
        if let Err(error) = bound.and(cleanup) {
            if let Ok(id) = added {
                rollback_add(cx, id).await?;
            }
            return Err(error);
        }
    }
    cfg.id = added?;
    let id = cfg.id;
    let provider = match config::build(cx, &cfg, secret) {
        Ok(provider) => provider,
        Err(error) => {
            config::revoke(cx, &cfg, None);
            rollback_add(cx, id).await?;
            return Err(error);
        }
    };
    let enabled = cfg.enabled;
    let row = StoredSource {
        config: cfg,
        tracks: 0,
        last_sync_at: None,
    };
    publish(cx, row, enabled.then_some(provider), SourceState::Idle);
    if warn {
        cx.notice(notice(NoticeLevel::Warning, config::WARNING));
    }
    // Also introduce disabled sources to the planner so a later enable sees the transition.
    worker.request(id, true);
    Ok(())
}

/// The source that has all folders of this one already.
fn same_folders(cx: &EngineCx, cfg: &SourceConfig) -> Option<SourceId> {
    let paths = |cfg: &SourceConfig| -> Vec<String> {
        let roots = cfg.options["roots"].as_array().map(Vec::as_slice).unwrap_or_default();
        roots
            .iter()
            .filter_map(|root| root["path"].as_str())
            .map(|path| path.trim_end_matches(['/', '\\']).to_owned())
            .collect()
    };
    if cfg.kind != SourceKind::Local {
        return None;
    }
    let wanted = paths(cfg);
    let sources = cx.slices.sources.get();
    let same = sources.sources.iter().find(|status| {
        let has = paths(&status.config);
        status.config.kind == SourceKind::Local
            && status.config.options["opened"] == cfg.options["opened"]
            && !wanted.is_empty()
            && wanted.iter().all(|path| has.contains(path))
    });
    same.map(|status| status.config.id)
}

async fn rollback_add(cx: &EngineCx, id: SourceId) -> Result<(), CoreError> {
    let removed = LibraryRepo::new(cx.db()?.clone()).remove_source(id).await;
    cx.platform.secrets().delete(&config::key(id)).await?;
    removed
}

async fn update(
    cx: &EngineCx,
    repo: &SourceRepo,
    worker: &SyncWorker,
    mut cfg: SourceConfig,
    secret: Option<Secret>,
) -> Result<(), CoreError> {
    let id = cfg.id;
    let old = repo.get(id).await?;
    if cfg.kind != old.config.kind {
        return Err(CoreError::new(ErrorCode::InvalidInput, "cannot change a source kind"));
    }
    cfg.enabled = old.config.enabled;
    let warn = config::clean(&mut cfg)?;
    let secrets = cx.platform.secrets();
    let key = config::key(id);
    let saved = if cfg.kind == SourceKind::Local && secret.is_none() {
        None
    } else {
        secrets.get(&key).await?
    };
    if secret.is_none() && saved.is_some() {
        config::check_identity(&old.config, &cfg)?;
    }
    let provider = config::build(cx, &cfg, secret.clone().or_else(|| saved.clone()))
        .inspect_err(|_| config::revoke(cx, &cfg, Some(&old.config)))?;
    if let Some(value) = &secret {
        secrets
            .set(&key, value)
            .await
            .inspect_err(|_| config::revoke(cx, &cfg, Some(&old.config)))?;
    }
    // An old scan must not save its cursor after update clears it for a different library.
    close(cx, id).await;
    if let Err(error) = repo.update(cfg.clone()).await {
        config::revoke(cx, &cfg, Some(&old.config));
        if secret.is_some() {
            replace_secret(cx, id, saved.as_ref()).await?;
        }
        restore(cx, old).await;
        worker.source_switched(id);
        return Err(error);
    }
    config::revoke(cx, &old.config, Some(&cfg));
    let same = cfg == old.config;
    let enabled = cfg.enabled;
    publish(
        cx,
        StoredSource { config: cfg, ..old },
        enabled.then_some(provider),
        SourceState::Idle,
    );
    if warn {
        cx.notice(notice(NoticeLevel::Warning, config::WARNING));
    }
    if same && secret.is_some() {
        worker.secret_changed(id);
    } else {
        worker.source_switched(id);
    }
    changed(cx, id);
    Ok(())
}

async fn replace_secret(cx: &EngineCx, id: SourceId, saved: Option<&Secret>) -> Result<(), CoreError> {
    let secrets = cx.platform.secrets();
    let key = config::key(id);
    match saved {
        Some(value) => secrets.set(&key, value).await,
        None => secrets.delete(&key).await,
    }
}

async fn enable(
    cx: &EngineCx,
    repo: &SourceRepo,
    worker: &SyncWorker,
    id: SourceId,
    on: bool,
) -> Result<(), CoreError> {
    let mut row = repo.get(id).await?;
    if row.config.enabled == on {
        return Ok(());
    }
    row.config.enabled = on;
    let provider = if on {
        config::clean(&mut row.config)?;
        let provider = saved_provider(cx, &row.config).await?;
        // The planner can start immediately upon receipt of the enabled message.
        cx.providers.put(provider.clone());
        cx.state::<Active>().open(id);
        Some(provider)
    } else {
        close(cx, id).await;
        None
    };
    if let Err(error) = worker.set_enabled(id, on).await {
        close(cx, id).await;
        row.config.enabled = !on;
        restore(cx, row).await;
        return Err(error);
    }
    publish(cx, row, provider, SourceState::Idle);
    changed(cx, id);
    Ok(())
}

async fn remove(cx: &EngineCx, repo: &SourceRepo, worker: &SyncWorker, id: SourceId) -> Result<(), CoreError> {
    let row = repo.get(id).await?;
    worker.source_removed(id);
    close(cx, id).await;
    if let Err(error) = erase(cx, id).await {
        restore(cx, row).await;
        worker.source_switched(id);
        return Err(error);
    }
    config::revoke(cx, &row.config, None);
    cx.slices
        .sources
        .update(|slice| slice.sources.retain(|s| s.config.id != id));
    changed(cx, id);
    Ok(())
}

async fn erase(cx: &EngineCx, id: SourceId) -> Result<(), CoreError> {
    let secrets = cx.platform.secrets();
    let key = config::key(id);
    let previous = secrets.get(&key).await?;
    if previous.is_some() {
        secrets.delete(&key).await?;
    }
    if let Err(error) = LibraryRepo::new(cx.db()?.clone()).remove_source(id).await {
        replace_secret(cx, id, previous.as_ref()).await?;
        return Err(error);
    }
    Ok(())
}

async fn close(cx: &EngineCx, id: SourceId) {
    cx.providers.remove(id);
    // Discard a preload even if a download still needs time to close its file.
    playback::look_again(cx);
    cx.state::<Active>().drain(id).await;
}

fn changed(cx: &EngineCx, source: SourceId) {
    // A change of visibility or priority changes the library and search list even without a scan.
    cx.emit(Event::ScanFinished { source });
    playback::look_again(cx);
}
