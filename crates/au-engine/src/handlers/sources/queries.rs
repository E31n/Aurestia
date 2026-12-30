//! Each query owns its provider future. Dropping a search or probe drops that request too.

use std::sync::atomic::{AtomicI64, Ordering};

use au_contracts::engine::{LiveHit, Query, QueryResult};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, SourceId};
use au_contracts::platform::Secret;
use au_contracts::provider::{Capabilities, Providers, SourceConfig, SourceKind};
use au_store::library::LibraryRepo;
use au_store::media::MediaRepo;

use super::{config, work};
use crate::query::covers;
use crate::spine::{EngineCx, unfilled};

pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    if let Query::PluginCatalog { repository } = &query {
        let Some(host) = &cx.hooks.plugins else {
            return unfilled();
        };
        return host.catalog(cx, repository).await.map(QueryResult::PluginCatalog);
    }
    let source = match &query {
        Query::SourceLibraries { source } | Query::SearchSource { source, .. } | Query::RemoteCover { source, .. } => {
            *source
        }
        _ => return run(cx, query).await.map_err(config::safe),
    };
    let mut stop = cx.source_work(source)?;
    tokio::select! {
        biased;
        _ = stop.changed() => Err(work::cancelled(source)),
        result = run(cx, query) => result.map_err(|error| config::safe(error).from_source(source)),
    }
}

async fn run(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        Query::TestSource { config, secret } => probe(cx, config, secret).await,
        Query::SourceLibraries { source } => {
            if cx.slices.settings.get().privacy_offline_only() {
                return Err(CoreError::new(ErrorCode::Offline, "offline only"));
            }
            let provider = cx.providers.get(source).ok_or_else(|| work::cancelled(source))?;
            Ok(QueryResult::SourceLibraries(provider.libraries().await?))
        }
        Query::ArtistBio { id } => artist_bio(cx, id).await,
        Query::SearchSource { source, text, limit } => search(cx, source, &text, limit.min(500)).await,
        Query::RemoteCover { source, key, px } => {
            let id = MediaRepo::new(cx.db()?.clone()).ensure_cover(source, &key).await?;
            Ok(QueryResult::Cover(covers::covers(cx)?.get(id, px).await?))
        }
        _ => unfilled(),
    }
}

async fn artist_bio(cx: &EngineCx, id: ArtistId) -> Result<QueryResult, CoreError> {
    if cx.slices.settings.get().privacy_offline_only() {
        return Ok(QueryResult::ArtistBio(None));
    }
    let repo = MediaRepo::new(cx.db()?.clone());
    let mut failure = None;
    let mut answered = false;
    for source in cx.providers.enabled().into_iter().map(|p| p.source()) {
        let Ok(mut stop) = cx.source_work(source) else { continue };
        let Some(provider) = cx.providers.get(source) else {
            continue;
        };
        if !matches!(provider.kind(), SourceKind::Subsonic | SourceKind::Jellyfin) {
            continue;
        }
        let Some(name) = repo.artist_credit(source, id).await? else {
            continue;
        };
        if cx.slices.settings.get().privacy_offline_only() {
            break;
        }
        tokio::select! {
            biased;
            _ = stop.changed() => continue,
            result = provider.artist_bio(&name) => {
                match result {
                    Ok(Some(text)) => return Ok(QueryResult::ArtistBio(Some(text))),
                    Ok(None) => answered = true,
                    Err(error) => failure = Some(error),
                }
            }
        }
    }
    if !answered && let Some(error) = failure {
        return Err(error);
    }
    Ok(QueryResult::ArtistBio(None))
}

// Never let a test change the certificate policy of an installed source or another test.
struct Probe<'a>(&'a EngineCx, SourceConfig);

impl Drop for Probe<'_> {
    fn drop(&mut self) {
        config::revoke(self.0, &self.1, None);
    }
}

async fn probe(cx: &EngineCx, mut cfg: SourceConfig, secret: Option<Secret>) -> Result<QueryResult, CoreError> {
    static NEXT: AtomicI64 = AtomicI64::new(-1);
    let warn = config::clean(&mut cfg)?;
    let secret = if secret.is_none() && cfg.id.0 > 0 && cfg.kind != au_contracts::provider::SourceKind::Local {
        let saved = au_store::sources::SourceRepo::new(cx.db()?.clone()).get(cfg.id).await?;
        config::check_identity(&saved.config, &cfg)?;
        cx.platform.secrets().get(&config::key(cfg.id)).await?
    } else {
        secret
    };
    cfg.id = SourceId(NEXT.fetch_sub(1, Ordering::Relaxed));
    let probe = Probe(cx, cfg);
    let provider = config::build(cx, &probe.1, secret)?;
    let mut health = provider.health().await?;
    if warn {
        health.warning = Some(config::WARNING.into());
    }
    Ok(QueryResult::SourceHealth(health))
}

async fn search(cx: &EngineCx, source: SourceId, text: &str, limit: u32) -> Result<QueryResult, CoreError> {
    let provider = cx.providers.get(source).ok_or_else(|| work::cancelled(source))?;
    if !provider.capabilities().contains(Capabilities::LIVE_SEARCH) {
        return unfilled();
    }
    let mut hits = provider.search_live(text, limit).await?;
    hits.truncate(limit as usize);
    let library = LibraryRepo::new(cx.db()?.clone());
    // Live sources only store the items the user has acted on. Match by item, even for a
    // hand-split song, and keep the provider's order including repeats and unknown items.
    let known = library
        .matching_items(source, hits.iter().map(|hit| hit.track.item.clone()).collect())
        .await?;
    let ids = hits
        .iter()
        .filter_map(|t| known.get(&t.track.item).copied())
        .collect::<Vec<_>>();
    let mut tracks = if ids.is_empty() {
        Vec::new()
    } else {
        library.tracks_by_ids(ids).await?
    }
    .into_iter();
    Ok(QueryResult::Live(
        hits.into_iter()
            .map(|LiveHit { track, video, .. }| {
                let stored = if known.contains_key(&track.item) {
                    tracks.next()
                } else {
                    None
                };
                LiveHit {
                    track,
                    video,
                    known: stored,
                }
            })
            .collect(),
    ))
}
