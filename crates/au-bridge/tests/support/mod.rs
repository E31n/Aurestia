#![cfg(test)]

mod samples;

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};

use au_bridge::{EngineSide, Link, ScreenSide};
use au_contracts::audio::PcmTap;
use au_contracts::engine::{EngineApi, Intent, Notice, Query, QueryResult, Slices, UiRequest};
use au_contracts::error::CoreError;
use au_contracts::rt::BoxFut;
use au_contracts::widget::WidgetFrame;
use au_testkit::{FakeEngine, FakeRuntime};
use tokio::sync::watch;

pub(crate) use self::samples::{SampleSlices, sample_config, sample_frame, sample_notice, sample_request, sample_slices};

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Wire {
    up: Arc<Mutex<VecDeque<Vec<u8>>>>,
    down: Arc<Mutex<VecDeque<Vec<u8>>>>,
    recorded: Arc<Mutex<Vec<Vec<u8>>>>,
}

struct WireLink {
    queue: Arc<Mutex<VecDeque<Vec<u8>>>>,
    recorded: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Link for WireLink {
    fn send(&self, message: Vec<u8>) {
        lock(&self.recorded).push(message.clone());
        lock(&self.queue).push_back(message);
    }
}

pub(crate) struct Harness {
    pub(crate) rt: Arc<FakeRuntime>,
    wire: Arc<Wire>,
    pub(crate) screen: Arc<ScreenSide>,
    engine_side: EngineSide,
}

impl Harness {
    pub(crate) fn new(engine: Arc<dyn EngineApi>, rt: Arc<FakeRuntime>) -> Self {
        let wire = Arc::new(Wire::default());
        let screen_link = Arc::new(WireLink {
            queue: wire.up.clone(),
            recorded: wire.recorded.clone(),
        });
        let engine_link = Arc::new(WireLink {
            queue: wire.down.clone(),
            recorded: wire.recorded.clone(),
        });
        let engine_side = EngineSide::new(engine, engine_link, rt.clone());
        let screen = ScreenSide::new(screen_link, rt.clone(), None);
        let harness = Self {
            rt,
            wire,
            screen,
            engine_side,
        };
        harness.pump();
        harness
    }

    pub(crate) fn screen_api(&self) -> Arc<dyn EngineApi> {
        let screen: Arc<dyn EngineApi> = self.screen.clone();
        screen
    }

    pub(crate) fn run(&self) {
        self.rt.run_until_idle();
    }

    pub(crate) fn take_down(&self) -> Vec<Vec<u8>> {
        take(&self.wire.down)
    }

    pub(crate) fn take_up(&self) -> Vec<Vec<u8>> {
        take(&self.wire.up)
    }

    pub(crate) fn deliver_to_screen(&self, messages: &[Vec<u8>]) {
        for message in messages {
            self.screen.receive(message);
        }
    }

    pub(crate) fn deliver_to_engine(&self, messages: &[Vec<u8>]) {
        for message in messages {
            self.engine_side.receive(message);
        }
    }

    pub(crate) fn receive_on_engine(&self, message: &[u8]) {
        self.engine_side.receive(message);
    }

    pub(crate) fn recorded(&self) -> Vec<Vec<u8>> {
        lock(&self.wire.recorded).clone()
    }

    pub(crate) fn pump(&self) {
        for _ in 0..1000 {
            self.rt.run_until_idle();
            let down = take(&self.wire.down);
            for message in &down {
                self.screen.receive(message);
            }
            let up = take(&self.wire.up);
            for message in &up {
                self.engine_side.receive(message);
            }
            if down.is_empty() && up.is_empty() {
                break;
            }
        }
    }
}

fn take(queue: &Arc<Mutex<VecDeque<Vec<u8>>>>) -> Vec<Vec<u8>> {
    let mut queue = lock(queue);
    queue.drain(..).collect()
}

pub(crate) struct WatchingEngine {
    inner: Arc<FakeEngine>,
    pub(crate) dropped: Arc<AtomicBool>,
}

impl WatchingEngine {
    pub(crate) fn new(inner: Arc<FakeEngine>) -> Self {
        Self {
            inner,
            dropped: Arc::new(AtomicBool::new(false)),
        }
    }
}

struct Pending {
    dropped: Arc<AtomicBool>,
}

impl Future for Pending {
    type Output = Result<QueryResult, CoreError>;

    fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Pending
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.dropped.store(true, Ordering::SeqCst);
    }
}

impl EngineApi for WatchingEngine {
    fn dispatch(&self, intent: Intent) {
        self.inner.dispatch(intent);
    }

    fn next_seek_sequence(&self) -> u64 {
        self.inner.next_seek_sequence()
    }

    fn slices(&self) -> &Slices {
        self.inner.slices()
    }

    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.inner.frame(instance)
    }

    fn query(&self, _query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        Box::pin(Pending {
            dropped: self.dropped.clone(),
        })
    }

    fn next_notice(&self) -> BoxFut<'static, Notice> {
        self.inner.next_notice()
    }

    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        self.inner.next_request()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        self.inner.tap()
    }

    fn mono_ms(&self) -> u64 {
        self.inner.mono_ms()
    }
}

pub(crate) fn poll_once<T>(future: &mut BoxFut<'static, T>) -> Poll<T> {
    struct Noop;
    impl Wake for Noop {
        fn wake(self: Arc<Self>) {}
    }
    let waker = Waker::from(Arc::new(Noop));
    let mut context = Context::from_waker(&waker);
    Future::poll(future.as_mut(), &mut context)
}

pub(crate) struct Capture {
    logs: Arc<Mutex<Vec<String>>>,
}

pub(crate) fn capture() -> (Capture, Arc<Mutex<Vec<String>>>) {
    let logs = Arc::new(Mutex::new(Vec::new()));
    (
        Capture {
            logs: logs.clone(),
        },
        logs,
    )
}

struct Fields(String);

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write as _;
        let _ = write!(&mut self.0, " {}={value:?}", field.name());
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        use std::fmt::Write as _;
        let _ = write!(&mut self.0, " {}={value}", field.name());
    }

    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        use std::fmt::Write as _;
        let _ = write!(&mut self.0, " {}={value}", field.name());
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        let level = event.metadata().level();
        lock(&self.logs).push(format!("{level} {}", fields.0));
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

pub(crate) struct ErrorCounter {
    errors: Arc<AtomicUsize>,
    events: Arc<AtomicUsize>,
}

pub(crate) fn error_counter() -> (ErrorCounter, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let errors = Arc::new(AtomicUsize::new(0));
    let events = Arc::new(AtomicUsize::new(0));
    (
        ErrorCounter {
            errors: errors.clone(),
            events: events.clone(),
        },
        errors,
        events,
    )
}

impl tracing::Subscriber for ErrorCounter {
    fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        self.events.fetch_add(1, Ordering::Relaxed);
        if *event.metadata().level() == tracing::Level::ERROR {
            self.errors.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn enter(&self, _span: &tracing::span::Id) {}

    fn exit(&self, _span: &tracing::span::Id) {}
}

pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }
}
