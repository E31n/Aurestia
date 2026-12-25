//! The shell remains the sole consumer of requests. GPUI activation alone does not show a hidden HWND.

use std::sync::Arc;

use au_contracts::audio::PcmTap;
use au_contracts::engine::{EngineApi, Intent, Notice, Query, QueryResult, Slices, UiRequest};
use au_contracts::error::CoreError;
use au_contracts::rt::BoxFut;
use au_contracts::widget::WidgetFrame;
use tokio::sync::watch;

pub fn listening(engine: Arc<dyn EngineApi>, raise: impl Fn() + Send + Sync + 'static) -> Arc<dyn EngineApi> {
    Arc::new(Listener {
        engine,
        raise: Arc::new(raise),
    })
}

struct Listener {
    engine: Arc<dyn EngineApi>,
    raise: Arc<dyn Fn() + Send + Sync>,
}

impl EngineApi for Listener {
    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        let next = self.engine.next_request();
        let raise = self.raise.clone();
        Box::pin(async move {
            let request = next.await;
            if matches!(
                request,
                UiRequest::Raise | UiRequest::Open { .. } | UiRequest::Browse { ask: true, .. }
            ) {
                raise();
            }
            request
        })
    }

    fn dispatch(&self, intent: Intent) {
        self.engine.dispatch(intent);
    }

    fn next_seek_sequence(&self) -> u64 {
        self.engine.next_seek_sequence()
    }

    fn slices(&self) -> &Slices {
        self.engine.slices()
    }

    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.engine.frame(instance)
    }

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.engine.query(query)
    }

    fn next_notice(&self) -> BoxFut<'static, Notice> {
        self.engine.next_notice()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.engine.tap()
    }

    fn mono_ms(&self) -> u64 {
        self.engine.mono_ms()
    }
}
