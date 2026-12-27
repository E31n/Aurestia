//! Mixes, autoplay and smart playlists.

#[cfg(all(feature = "analysis", not(target_family = "wasm")))]
mod analysis;

use au_contracts::engine::{MixKind, PlaylistIntent, Query, QueryResult, SmartRules, TrackFilter, TrackSort};
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::rt::TaskHandle;
use au_library::mixes::{self, Context, Session};
use au_library::smart::compile;
use au_store::playlists::PlaylistRepo;

use super::{playback, playlists};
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
    #[cfg(all(feature = "analysis", not(target_family = "wasm")))]
    analysis::start(cx);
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
pub(crate) async fn handle(cx: &EngineCx, intent: PlaylistIntent) -> Result<(), CoreError> {
    let PlaylistIntent::SaveSmart { id, name, rules } = intent else {
        return unfilled();
    };
    let name = playlists::checked_name(name)?;
    compile(&rules)?;
    PlaylistRepo::new(cx.db()?.clone())
        .save_smart(id, &name, &rules, cx.rt.unix_ms())
        .await?;
    playlists::bump(cx);
    Ok(())
}

/// Mixes, waveforms and smart playlists.
pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        #[cfg(all(feature = "analysis", not(target_family = "wasm")))]
        Query::Waveform { track } => Ok(QueryResult::Waveform(analysis::waveform(cx, track).await)),
        #[cfg(not(all(feature = "analysis", not(target_family = "wasm"))))]
        Query::Waveform { .. } => Ok(QueryResult::Waveform(Vec::new())),
        Query::Mixes => Ok(QueryResult::Mixes(mixes::list(&context(cx)?).await?)),
        Query::Tracks {
            filter: TrackFilter::Rules(rules),
            sort,
            offset,
            limit,
        } => {
            let page = compile(&rules)?
                .run(cx.db()?, cx.rt.unix_ms(), sort, offset, limit)
                .await?;
            Ok(QueryResult::Tracks(page))
        }
        _ => unfilled(),
    }
}

/// The songs of a mix in playing order. The library asks for `PlayTarget::Mix`, through `EngineCx::mix`.
pub(crate) async fn mix(cx: &EngineCx, kind: MixKind) -> Result<Vec<TrackId>, CoreError> {
    mixes::build(kind, &context(cx)?).await
}

/// The songs these rules mean. The library asks for smart playlists and lists by rules, through `EngineCx::matching`.
pub(crate) async fn matching(cx: &EngineCx, rules: &SmartRules, sort: TrackSort) -> Result<Vec<TrackId>, CoreError> {
    compile(rules)?.ids(cx.db()?, cx.rt.unix_ms(), sort).await
}

/// The player asks only at the end of the play order and owns the final check against repeat, sleep and edits.
pub(crate) async fn more(cx: &EngineCx, heard: &[TrackId]) -> Vec<TrackId> {
    let Ok(db) = cx.db() else {
        return Vec::new();
    };
    // Slices can still be waiting for titles. The player checks the live queue before asking and before appending.
    let enabled = || cx.slices.settings.get().autoplay() && !cx.slices.playback.get().stop_after_current;
    if !enabled() {
        return Vec::new();
    }
    let songs = au_store::state::StateRepo::new(db.clone())
        .random_unplayed(heard)
        .await
        .unwrap_or_else(|error| {
            tracing::debug!(code = ?error.code, "cannot draw a library song");
            Vec::new()
        });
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
