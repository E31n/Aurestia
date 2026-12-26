//! What modules ask each other. Always through here: when one is off or breaks over a question, whoever asked goes on
//! without it.

use std::sync::Arc;

use au_contracts::audio::MixPlan;
use au_contracts::engine::{MixKind, PlayTarget, QueueEntry, SmartRules, TrackSort};
use au_contracts::error::CoreError;
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::Track;
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};

use super::cx::EngineCx;
use super::part::Part;

/// Finds songs. `handlers::library` implements it, and everybody gets it from [`EngineCx::library`].
pub trait Library: MaybeSend + MaybeSync {
    /// All songs of a target in the order in which they play. Those of `PlayTarget::Remote` are stored first.
    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>>;
    fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>>;
    /// A page of songs. Missing tracks are omitted, so stale queue entries do
    /// not hide the rest of the page. Test libraries can use individual reads.
    fn available_tracks(&self, ids: Vec<TrackId>) -> BoxFut<'_, Result<Vec<Track>, CoreError>> {
        Box::pin(async move {
            let mut found = Vec::with_capacity(ids.len());
            for id in ids {
                if let Ok(track) = self.track(id).await {
                    found.push(track);
                }
            }
            Ok(found)
        })
    }
}

impl EngineCx {
    pub fn library(&self) -> Arc<dyn Library> {
        let cx = self.of(Part::Library);
        let library = cx.shared.modules.library(&cx);
        Arc::new(Careful { cx, library })
    }

    /// How to blend `current` into `next`. For every preload. `None`: gapless, or the crossfade from the settings.
    pub async fn plan(&self, current: &Track, next: &Track) -> Option<MixPlan> {
        let cx = self.of(Part::Automix);
        cx.guarded(cx.shared.modules.plan(&cx, current, next)).await.flatten()
    }

    /// A copy on this device, for every load before a provider's `resolve`. `None`: there is none.
    pub async fn local(&self, version: VersionId) -> Option<StreamSource> {
        let cx = self.of(Part::Downloads);
        cx.guarded(cx.shared.modules.local(&cx, version)).await.flatten()
    }

    /// What goes on when the queue runs out. `heard` is what was in it, the newest last. Nothing: autoplay is off, or
    /// nothing fits.
    pub async fn more(&self, heard: &[TrackId]) -> Vec<TrackId> {
        let cx = self.of(Part::Discovery);
        cx.guarded(cx.shared.modules.more(&cx, heard)).await.unwrap_or_default()
    }

    /// Continue an explicit radio independently of the autoplay setting.
    pub(crate) async fn refill(&self, seed: TrackId, heard: &[TrackId], skipped: Option<TrackId>) -> Vec<TrackId> {
        let cx = self.of(Part::Discovery);
        cx.guarded(crate::handlers::discovery::refill(&cx, seed, heard, skipped))
            .await
            .unwrap_or_default()
    }

    /// The songs of a `PlayTarget::Mix`.
    pub async fn mix(&self, kind: MixKind) -> Result<Vec<TrackId>, CoreError> {
        let cx = self.of(Part::Discovery);
        cx.answered(cx.shared.modules.mix(&cx, kind)).await
    }

    /// The songs of a smart playlist, or of a list with `TrackFilter::Rules`.
    pub async fn matching(&self, rules: &SmartRules, sort: TrackSort) -> Result<Vec<TrackId>, CoreError> {
        let cx = self.of(Part::Discovery);
        cx.answered(cx.shared.modules.matching(&cx, rules, sort)).await
    }
}

/// The library for other modules. When it breaks, they get an error.
struct Careful {
    cx: EngineCx,
    library: Arc<dyn Library>,
}

impl Library for Careful {
    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        Box::pin(self.cx.answered(self.library.expand(what)))
    }

    fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        Box::pin(self.cx.answered(self.library.track(id)))
    }
    fn available_tracks(&self, ids: Vec<TrackId>) -> BoxFut<'_, Result<Vec<Track>, CoreError>> {
        Box::pin(self.cx.answered(self.library.available_tracks(ids)))
    }
}
