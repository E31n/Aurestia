//! The cover cache, and how it reaches the source of a cover.

use std::sync::{Arc, OnceLock};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::CoverId;
use au_contracts::provider::Providers;
use au_contracts::rt::BoxFut;
use au_net::images::{CoverFetch, Covers};
use au_store::db::Db;
use au_store::media::MediaRepo;

use crate::spine::{EngineCx, ProviderSet};

/// The largest bucket of the cache: enough detail for every size a screen asks for.
const REQUEST_PX: u32 = 1024;

#[derive(Default)]
struct CoversState(OnceLock<Arc<Covers>>);

struct ProviderCovers {
    db: Db,
    providers: Arc<ProviderSet>,
}

impl CoverFetch for ProviderCovers {
    fn fetch(&self, id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>> {
        let db = self.db.clone();
        let providers = self.providers.clone();
        Box::pin(async move {
            let record = MediaRepo::new(db)
                .cover(id)
                .await?
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no such cover"))?;
            let source = record
                .source
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "the cover belongs to no source"))?;
            let provider = providers
                .get(source)
                .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no source can give this cover"))?;
            provider.cover(&record.cover_key, REQUEST_PX).await
        })
    }
}

/// The one cover cache of the engine.
pub(crate) fn covers(cx: &EngineCx) -> Result<Arc<Covers>, CoreError> {
    let db = cx.db()?.clone();
    let state = cx.state::<CoversState>();
    if let Some(covers) = state.0.get() {
        return Ok(covers.clone());
    }
    let cache = cx.platform.dirs().cache;
    let dir = format!("{}/covers", cache.trim_end_matches('/'));
    let fetch = Arc::new(ProviderCovers {
        db,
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
