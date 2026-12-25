//! An engine that shows what the test gives it and writes down what a screen wants.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::audio::PcmTap;
use au_contracts::engine::{
    ConnectSlice, DownloadsSlice, EngineApi, HomeSlice, Intent, LibrarySlice, LyricsSlice, Notice, PlaybackSlice,
    Query, QueryResult, QueueSlice, SettingsSlice, Slices, SoundSlice, SourcesSlice, SystemSlice, ThemeSlice,
    UiRequest, WidgetsSlice,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::BoxFut;
use au_contracts::widget::WidgetFrame;
use tokio::sync::{Notify, watch};

use crate::{lock, now};

pub struct FakeEngine {
    slices: Slices,
    senders: Senders,
    frames: Mutex<BTreeMap<String, watch::Sender<Arc<WidgetFrame>>>>,
    intents: Mutex<Vec<Intent>>,
    answers: Mutex<Vec<(Query, Result<QueryResult, CoreError>)>>,
    asked: Mutex<Vec<Query>>,
    notices: Arc<Line<Notice>>,
    requests: Arc<Line<UiRequest>>,
    tap: Mutex<Option<Arc<dyn PcmTap>>>,
    mono_ms: AtomicU64,
    next_seek: AtomicU64,
}

macro_rules! slices {
    ($($name:ident: $ty:ident, $set:ident;)+) => {
        struct Senders {
            $($name: watch::Sender<Arc<$ty>>),+
        }

        fn channels() -> (Senders, Slices) {
            $(let $name = watch::channel(Arc::<$ty>::default());)+
            (Senders { $($name: $name.0),+ }, Slices { $($name: $name.1),+ })
        }

        impl FakeEngine {
            $(pub fn $set(&self, slice: $ty) {
                self.senders.$name.send_replace(Arc::new(slice));
            })+
        }
    };
}

slices! {
    playback: PlaybackSlice, set_playback;
    queue: QueueSlice, set_queue;
    library: LibrarySlice, set_library;
    sources: SourcesSlice, set_sources;
    lyrics: LyricsSlice, set_lyrics;
    theme: ThemeSlice, set_theme;
    home: HomeSlice, set_home;
    widgets: WidgetsSlice, set_widgets;
    downloads: DownloadsSlice, set_downloads;
    settings: SettingsSlice, set_settings;
    connect: ConnectSlice, set_connect;
    sound: SoundSlice, set_sound;
    system: SystemSlice, set_system;
}

impl FakeEngine {
    /// All slices are empty.
    pub fn new() -> Arc<Self> {
        let (senders, slices) = channels();
        Arc::new(Self {
            slices,
            senders,
            frames: Mutex::default(),
            intents: Mutex::default(),
            answers: Mutex::default(),
            asked: Mutex::default(),
            notices: Line::new(),
            requests: Line::new(),
            tap: Mutex::default(),
            mono_ms: AtomicU64::new(0),
            next_seek: AtomicU64::new(1),
        })
    }

    pub fn set_frame(&self, instance: &str, frame: WidgetFrame) {
        self.with_frame(instance, |sender| sender.send_replace(Arc::new(frame)));
    }

    /// What this query is answered from now on.
    pub fn answer(&self, query: Query, result: QueryResult) {
        self.prepare(query, Ok(result));
    }

    /// This query fails from now on.
    pub fn refuse(&self, query: Query, error: CoreError) {
        self.prepare(query, Err(error));
    }

    /// Everything that was dispatched, oldest first.
    pub fn intents(&self) -> Vec<Intent> {
        lock(&self.intents).clone()
    }

    /// Everything that was asked, oldest first.
    pub fn asked(&self) -> Vec<Query> {
        lock(&self.asked).clone()
    }

    pub fn notice(&self, notice: Notice) {
        self.notices.push(notice);
    }

    pub fn request(&self, request: UiRequest) {
        self.requests.push(request);
    }

    pub fn set_tap(&self, tap: Option<Arc<dyn PcmTap>>) {
        *lock(&self.tap) = tap;
    }

    pub fn set_mono_ms(&self, ms: u64) {
        self.mono_ms.store(ms, Ordering::Relaxed);
    }

    fn prepare(&self, query: Query, answer: Result<QueryResult, CoreError>) {
        let mut answers = lock(&self.answers);
        answers.retain(|(old, _)| *old != query);
        answers.push((query, answer));
    }

    fn with_frame<T>(&self, instance: &str, f: impl FnOnce(&watch::Sender<Arc<WidgetFrame>>) -> T) -> T {
        f(lock(&self.frames).entry(instance.into()).or_default())
    }
}

impl EngineApi for FakeEngine {
    fn dispatch(&self, intent: Intent) {
        lock(&self.intents).push(intent);
    }

    fn next_seek_sequence(&self) -> u64 {
        self.next_seek.fetch_add(1, Ordering::Relaxed)
    }

    fn slices(&self) -> &Slices {
        &self.slices
    }

    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.with_frame(instance, watch::Sender::subscribe)
    }

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        let prepared = lock(&self.answers)
            .iter()
            .find(|(of, _)| *of == query)
            .map(|(_, answer)| answer.clone())
            .or_else(|| matches!(query, Query::Waveform { .. }).then(|| Ok(QueryResult::Waveform(Vec::new()))));
        lock(&self.asked).push(query);
        now(prepared.unwrap_or_else(|| Err(CoreError::new(ErrorCode::Unsupported, "no test prepared an answer"))))
    }

    fn next_notice(&self) -> BoxFut<'static, Notice> {
        Box::pin(self.notices.clone().next())
    }

    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        Box::pin(self.requests.clone().next())
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        lock(&self.tap).clone()
    }

    fn mono_ms(&self) -> u64 {
        self.mono_ms.load(Ordering::Relaxed)
    }
}

/// Hands out each thing once. A future that is dropped takes nothing along.
struct Line<T> {
    waiting: Mutex<VecDeque<T>>,
    more: Notify,
}

impl<T> Line<T> {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            waiting: Mutex::default(),
            more: Notify::new(),
        })
    }

    fn push(&self, thing: T) {
        lock(&self.waiting).push_back(thing);
        self.more.notify_one();
    }

    async fn next(self: Arc<Self>) -> T {
        loop {
            let more = self.more.notified();
            if let Some(thing) = lock(&self.waiting).pop_front() {
                return thing;
            }
            more.await;
        }
    }
}
