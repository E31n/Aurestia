//! Mixes, autoplay and smart playlists.

use au_contracts::engine::{MixKind, PlaylistIntent, Query, QueryResult, SmartRules, TrackSort};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::rt::TaskHandle;
use au_library::mixes::{self, Context, Session};

use super::playback;
use crate::spine::{EngineCx, unfilled};

fn context(cx: &EngineCx) -> Result<Context<'_>, CoreError> {
    Ok(Context {
        db: cx.db()?,
        rt: cx.rt.as_ref(),
        platform: cx.platform.as_ref(),
        providers: cx.providers.as_ref(),
    })
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    cx.db().ok()?;
    let mut settings = cx.slices.settings.watch();
    let mut on = settings.borrow_and_update().autoplay();
    let own = cx.clone();
    Some(cx.spawn(async move {
        loop {
            tokio::select! {
                biased;
                () = own.stopping() => return,
                Ok(()) = settings.changed() => {
                    let next = settings.borrow_and_update().autoplay();
                    if next != on {
                        on = next;
                        playback::look_again(&own);
                    }
                }
            }
        }
    }))
}

/// `SaveSmart`.
pub(crate) async fn handle(_cx: &EngineCx, _intent: PlaylistIntent) -> Result<(), CoreError> {
    unfilled()
}

/// `Query::Mixes`, and `Query::Tracks` with `TrackFilter::Rules`.
pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        Query::Mixes => Ok(QueryResult::Mixes(mixes::list(&context(cx)?).await?)),
        _ => unfilled(),
    }
}

/// The songs of a mix in playing order. The library asks for `PlayTarget::Mix`, through `EngineCx::mix`.
pub(crate) async fn mix(cx: &EngineCx, kind: MixKind) -> Result<Vec<TrackId>, CoreError> {
    mixes::build(kind, &context(cx)?).await
}

/// The songs these rules mean. The library asks for smart playlists and lists by rules, through `EngineCx::matching`.
pub(crate) async fn matching(_cx: &EngineCx, _rules: &SmartRules, _sort: TrackSort) -> Result<Vec<TrackId>, CoreError> {
    unfilled()
}

/// The player asks only at the end of the play order and owns the final check against repeat, sleep and edits.
pub(crate) async fn more(cx: &EngineCx, heard: &[TrackId]) -> Vec<TrackId> {
    let Some(&seed) = heard.last() else {
        return Vec::new();
    };
    // Slices can still be waiting for titles. The player checks the live queue before asking and before appending.
    let enabled = || cx.slices.settings.get().autoplay() && !cx.slices.playback.get().stop_after_current;
    if !enabled() {
        return Vec::new();
    }
    let songs = refill(cx, seed, heard, None).await;
    if enabled() { songs } else { Vec::new() }
}

/// A radio is an explicit play target. It can continue even with autoplay turned off.
pub(crate) async fn refill(cx: &EngineCx, seed: TrackId, heard: &[TrackId], skipped: Option<TrackId>) -> Vec<TrackId> {
    let Ok(cx) = context(cx) else {
        return Vec::new();
    };
    let session = Session { cx: &cx, seed, skipped };
    mixes::extend(&session, heard).await.unwrap_or_else(|error| {
        tracing::debug!(code = ?error.code, "no more songs for this queue");
        Vec::new()
    })
}
