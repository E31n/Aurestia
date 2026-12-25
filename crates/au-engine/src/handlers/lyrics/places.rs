//! The open sources that can hand over lyrics for a song.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::error::CoreError;
use au_contracts::lyrics::RawLyrics;
use au_contracts::model::{Track, TrackVersion};
use au_contracts::provider::{Capabilities, MediaProvider, Providers, SourceKind};
use au_contracts::rt::BoxFut;
use au_lyrics::pipeline::{Places, ServerLyrics};

use crate::spine::ProviderSet;

#[derive(Clone, Default)]
struct LocalSplit {
    embedded: Vec<RawLyrics>,
    sidecar: Vec<RawLyrics>,
}

pub(super) struct SourcePlaces {
    providers: Arc<ProviderSet>,
    local: Mutex<Option<Result<LocalSplit, CoreError>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SourcePlaces {
    pub(super) fn new(providers: Arc<ProviderSet>) -> Self {
        Self {
            providers,
            local: Mutex::new(None),
        }
    }

    async fn local_split(&self, track: &Track) -> Result<LocalSplit, CoreError> {
        let cached = lock(&self.local).clone();
        if let Some(cached) = cached {
            return cached;
        }
        let split = self.fetch_local(track).await;
        *lock(&self.local) = Some(split.clone());
        split
    }

    async fn fetch_local(&self, track: &Track) -> Result<LocalSplit, CoreError> {
        let mut split = LocalSplit::default();
        let mut failed: Option<CoreError> = None;
        let mut seen = BTreeSet::new();
        for version in &track.versions {
            if !seen.insert(version.source) {
                continue;
            }
            let Some(provider) = self.local_provider(version) else {
                continue;
            };
            match provider.lyrics(&version.item).await {
                Ok(raw) => {
                    if raw.is_empty() {
                        continue;
                    }
                    let sidecars = sidecars_of(provider.as_ref(), &version.item).await;
                    let (embedded, sidecar) = split_local(raw, &sidecars);
                    split.embedded.extend(embedded);
                    split.sidecar.extend(sidecar);
                }
                Err(error) => {
                    tracing::warn!(source = version.source.0, code = ?error.code, "local lyrics failed");
                    if failed.is_none() {
                        failed = Some(error);
                    }
                }
            }
        }
        if split.embedded.is_empty()
            && split.sidecar.is_empty()
            && let Some(error) = failed
        {
            return Err(error);
        }
        Ok(split)
    }

    fn local_provider(&self, version: &TrackVersion) -> Option<Arc<dyn MediaProvider>> {
        let provider = self.providers.get(version.source)?;
        (provider.kind() == SourceKind::Local && provider.capabilities().contains(Capabilities::LYRICS))
            .then_some(provider)
    }
}

impl Places for SourcePlaces {
    fn embedded(&self, track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>> {
        let track = track.clone();
        Box::pin(async move { Ok(self.local_split(&track).await?.embedded) })
    }

    fn sidecar(&self, track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>> {
        let track = track.clone();
        Box::pin(async move { Ok(self.local_split(&track).await?.sidecar) })
    }

    fn server(&self, track: &Track) -> BoxFut<'_, Result<Vec<ServerLyrics>, CoreError>> {
        let track = track.clone();
        Box::pin(async move {
            let mut found = Vec::new();
            let mut failed: Option<CoreError> = None;
            let mut seen = BTreeSet::new();
            for version in &track.versions {
                if !seen.insert(version.source) {
                    continue;
                }
                let Some(provider) = self.providers.get(version.source) else {
                    continue;
                };
                if provider.kind() == SourceKind::Local || !provider.capabilities().contains(Capabilities::LYRICS) {
                    continue;
                }
                match provider.lyrics(&version.item).await {
                    Ok(raw) => {
                        if !raw.is_empty() {
                            found.push(ServerLyrics {
                                source: version.source,
                                raw,
                            });
                        }
                    }
                    Err(error) => {
                        tracing::warn!(source = version.source.0, code = ?error.code, "server lyrics failed");
                        if failed.is_none() {
                            failed = Some(error);
                        }
                    }
                }
            }
            if found.is_empty()
                && let Some(error) = failed
            {
                return Err(error);
            }
            Ok(found)
        })
    }
}

async fn sidecars_of(provider: &dyn MediaProvider, item: &str) -> Vec<RawLyrics> {
    #[cfg(not(target_family = "wasm"))]
    {
        use std::path::Path;

        use au_contracts::provider::{StreamRequest, StreamSource};

        let request = StreamRequest {
            max_kbps: None,
            accept: Vec::new(),
            start_ms: 0,
        };
        match provider.resolve(item, &request).await {
            Ok(StreamSource::File { path }) => au_meta::sidecar::find_sidecars(Path::new(&path)),
            Ok(_) => Vec::new(),
            Err(error) => {
                tracing::debug!(code = ?error.code, "could not locate a local file for sidecars");
                Vec::new()
            }
        }
    }
    #[cfg(target_family = "wasm")]
    {
        let _ = provider;
        let _ = item;
        Vec::new()
    }
}

fn split_local(raw: Vec<RawLyrics>, sidecars: &[RawLyrics]) -> (Vec<RawLyrics>, Vec<RawLyrics>) {
    let mut sidecars = sidecars.to_vec();
    let mut embedded = Vec::new();
    let mut sidecar = Vec::new();
    for item in raw {
        if let Some(index) = sidecars.iter().position(|candidate| *candidate == item) {
            sidecars.remove(index);
            sidecar.push(item);
        } else {
            embedded.push(item);
        }
    }
    (embedded, sidecar)
}
