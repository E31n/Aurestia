//! The cover cache, and how it reaches the source of a cover.

use std::sync::{Arc, OnceLock};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::CoverId;
use au_contracts::provider::Providers as _;
use au_contracts::rt::BoxFut;
use au_net::images::{CoverFetch, Covers};
use au_store::media::MediaRepo;
use au_store::playlists::PlaylistRepo;

use crate::spine::{EngineCx, ProviderSet};

/// The largest bucket of the cache: enough detail for every size a screen asks for.
const REQUEST_PX: u32 = 1024;

#[derive(Default)]
struct CoversState(OnceLock<Arc<Covers>>);

struct ProviderCovers {
    cx: EngineCx,
    providers: Arc<ProviderSet>,
}

impl CoverFetch for ProviderCovers {
    fn fetch(&self, id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>> {
        let cx = self.cx.clone();
        let providers = self.providers.clone();
        Box::pin(async move {
            let db = cx.db()?.clone();
            let record = MediaRepo::new(db.clone())
                .cover(id)
                .await?
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no such cover"))?;
            if let Some(source) = record.source {
                if let Some(parts) = record.collage_parts() {
                    let cache = covers(&cx)?;
                    let repo = MediaRepo::new(db);
                    let mut images = Vec::with_capacity(parts.len());
                    for part in parts {
                        let component = repo
                            .cover(part)
                            .await?
                            .filter(|c| c.source == Some(source) && c.collage_parts().is_none())
                            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "missing portrait"))?;
                        images.push(cache.original(component.id).await?);
                    }
                    return au_net::images::collage(&images);
                }
                let provider = providers
                    .get(source)
                    .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no source can give this cover"))?;
                // Navidrome's placeholder fingerprints are for a 400 px request.
                // Portrait keys use a separate namespace from album artwork.
                if let Some(key) = record.cover_key.strip_prefix("\0portrait:") {
                    return provider.cover(key, 400).await;
                }
                return provider.cover(&record.cover_key, REQUEST_PX).await;
            }
            if record.cover_key.starts_with(PlaylistRepo::PICTURE_PREFIX) {
                return PlaylistRepo::new(db).picture(id).await;
            }
            let settings = cx.slices.settings.get();
            if !settings.covers_online() || settings.privacy_offline_only() {
                return Err(CoreError::new(
                    ErrorCode::PermissionDenied,
                    "online covers are switched off",
                ));
            }
            let net = Arc::clone(cx.net()?);
            match au_net::cover_search::load_picture(&net, &record.cover_key).await {
                Ok(bytes) => Ok(bytes),
                Err(error) => {
                    if error.code == ErrorCode::NotFound {
                        let repo = MediaRepo::new(db);
                        let keys = repo.found_cover_keys(id).await?;
                        for key in &keys {
                            repo.forget_found_cover(key).await?;
                        }
                        if !keys.is_empty() {
                            cx.slices.library.update(|slice| slice.revision += 1);
                        }
                    }
                    Err(error)
                }
            }
        })
    }
}

/// The one cover cache of the engine.
pub(crate) fn covers(cx: &EngineCx) -> Result<Arc<Covers>, CoreError> {
    let state = cx.state::<CoversState>();
    if let Some(covers) = state.0.get() {
        return Ok(covers.clone());
    }
    let cache = cx.platform.dirs().cache;
    let dir = format!("{}/covers", cache.trim_end_matches('/'));
    let fetch = Arc::new(ProviderCovers {
        cx: cx.clone(),
        providers: cx.providers.clone(),
    });
    let covers = Arc::new(Covers::new(cx.files.clone(), dir, fetch, cx.rt.clone()));
    if state.0.set(covers.clone()).is_err() {
        return state
            .0
            .get()
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::Internal, "the cover cache could not be built"));
    }
    Ok(covers)
}
