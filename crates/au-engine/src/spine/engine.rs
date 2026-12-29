//! The engine as the screens and `compose` see it.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use au_contracts::audio::PcmTap;
use au_contracts::engine::{EngineApi, Intent, Notice, Query, QueryResult, Slices, UiRequest};
use au_contracts::error::CoreError;
use au_contracts::rt::BoxFut;
use au_contracts::widget::WidgetFrame;
use tokio::sync::watch;

use super::cx::EngineCx;
use super::inbox::Inbox;
use super::part::Part;
use super::tasks::Owner;
use super::until;

/// How long anybody waits for the modules when the app starts or stops.
const PATIENCE_MS: u64 = 2_000;
/// Of that, for the intents that still wait when the app stops. The listeners have more to lose.
const INTENTS_MS: u64 = 1_000;
/// Of that, for one listener alone. One that hangs must not cost the others what they still have to write.
const LISTENER_MS: u64 = 500;

/// Carries out intents, publishes slices and answers questions. Dropping it ends everything at once; after
/// [`shutdown`](Self::shutdown) nothing is lost.
pub struct Engine {
    cx: EngineCx,
    slices: Slices,
    next_seek: AtomicU64,
}

impl Engine {
    pub(super) fn new(cx: EngineCx) -> Self {
        Self {
            slices: cx.slices.watch(),
            cx,
            next_seek: AtomicU64::new(1),
        }
    }

    /// Ready when the modules have brought back what was there last time, after two seconds at the latest. A screen
    /// that waits for it never flashes an empty queue or lobby.
    pub fn ready(&self) -> BoxFut<'static, ()> {
        let holds = self.cx.shared.holds.subscribe();
        let too_long = self.cx.rt.sleep_ms(PATIENCE_MS);
        Box::pin(async move {
            tokio::select! {
                biased;
                () = until(holds, |holds| *holds == 0) => {}
                () = too_long => tracing::warn!("some modules are slow to start"),
            }
        })
    }

    /// Carries out the intents that wait, then lets the listeners write what is not saved yet, the last one started
    /// first. After two seconds it is over.
    pub fn shutdown(&self) -> BoxFut<'static, ()> {
        let cx = self.cx.clone();
        Box::pin(async move {
            if !at_most(&cx, PATIENCE_MS, wind_down(&cx)).await {
                tracing::warn!("some modules did not stop in time");
            }
            end(&cx);
        })
    }

    /// For tests: what this module works with.
    #[doc(hidden)]
    pub fn cx(&self, part: Part) -> EngineCx {
        self.cx.of(part)
    }
}

async fn wind_down(cx: &EngineCx) {
    let shared = &cx.shared;
    shared.inboxes.iter().for_each(Inbox::close);
    at_most(cx, INTENTS_MS, shared.tasks.ended(|owner| owner == Owner::Domain)).await;
    for part in Part::ALL.iter().rev().copied() {
        shared.stopping.send_replace(Some(part));
        shared.bus.close(part);
        let ended = shared.tasks.ended(|owner| owner == Owner::Listener(part));
        at_most(cx, LISTENER_MS, ended).await;
    }
    shared.tasks.ended(|owner| matches!(owner, Owner::Listener(_))).await;
}

/// `false` when the time was up first.
async fn at_most(cx: &EngineCx, ms: u64, task: impl Future<Output = ()>) -> bool {
    tokio::select! {
        biased;
        () = task => true,
        () = cx.rt.sleep_ms(ms) => false,
    }
}

fn end(cx: &EngineCx) {
    if let Some(plugins) = &cx.hooks.plugins {
        plugins.stop();
    }
    cx.shared.end();
}

impl Drop for Engine {
    fn drop(&mut self) {
        end(&self.cx);
    }
}

impl EngineApi for Engine {
    fn dispatch(&self, intent: Intent) {
        self.cx.dispatch(intent);
    }

    fn next_seek_sequence(&self) -> u64 {
        self.next_seek.fetch_add(1, Ordering::Relaxed)
    }

    fn slices(&self) -> &Slices {
        &self.slices
    }

    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.cx.frames.watch(instance)
    }

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.cx.query(query)
    }

    fn next_notice(&self) -> BoxFut<'static, Notice> {
        Box::pin(self.cx.shared.notices.clone().next())
    }

    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        Box::pin(self.cx.shared.requests.clone().next())
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.cx.audio.tap()
    }

    fn mono_ms(&self) -> u64 {
        self.cx.rt.mono_ms()
    }
}
