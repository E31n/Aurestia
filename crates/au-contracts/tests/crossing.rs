//! A screen on one side, the engine on the other, and nothing between them but bytes. This is what the browser and Android
//! have to build; if it could not be written here, the contract would be wrong.
#![cfg(test)]
#![expect(clippy::large_enum_variant, reason = "few messages are on their way at a time")]

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use au_contracts::audio::PcmTap;
use au_contracts::engine::{
    EngineApi, Intent, Notice, NoticeLevel, PlayStatus, PlaybackIntent, PlaybackSlice, Query, QueryResult, Slices,
    SourceIntent, SourceState, SourceStatus, SourcesSlice, StatsRange, StatsReport, SystemSlice, SystemWarning,
    UiRequest, WidgetIntent,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, SourceId, UnixMs, WidgetId};
use au_contracts::platform::{Battery, Dirs, Network, Platform, Private, Secret, SecretStore, crossing};
use au_contracts::provider::{Capabilities, Health, SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_contracts::widget::{Block, Node, WidgetFrame};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::{Notify, oneshot, watch};

type Bytes = Vec<u8>;

/// From the page to the engine.
#[derive(Serialize, Deserialize)]
enum Up {
    Intent(Intent),
    Ask { id: u64, query: Query },
    Cancel { id: u64 },
    Warnings(Vec<SystemWarning>),
}

/// From the engine to the page.
#[derive(Serialize, Deserialize)]
enum Down {
    Playback(PlaybackSlice),
    Sources(SourcesSlice),
    System(SystemSlice),
    Frame {
        instance: String,
        frame: WidgetFrame,
    },
    Answer {
        id: u64,
        result: Result<QueryResult, CoreError>,
    },
    Notice(Notice),
    Request(UiRequest),
}

fn send(to: &UnboundedSender<Bytes>, message: &impl Serialize) {
    let bytes = crossing(|| rmp_serde::to_vec_named(message)).unwrap();
    let _ = to.send(bytes); // nobody there any more
}

fn clock() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() as u64
}

// ---- the side of the screens --------------------------------------------------------------------------------

/// Waits until somebody asks. A future that is dropped loses nothing.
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
    fn push(&self, item: T) {
        self.waiting.lock().unwrap().push_back(item);
        self.more.notify_one();
    }
    async fn next(self: Arc<Self>) -> T {
        loop {
            let more = self.more.notified();
            if let Some(item) = self.waiting.lock().unwrap().pop_front() {
                return item;
            }
            more.await;
        }
    }
}

type Answer = Result<QueryResult, CoreError>;

/// Looks like the engine to every screen.
struct Page {
    up: UnboundedSender<Bytes>,
    slices: Slices,
    frames: Arc<Mutex<BTreeMap<String, watch::Sender<Arc<WidgetFrame>>>>>,
    answers: Arc<Mutex<BTreeMap<u64, oneshot::Sender<Answer>>>>,
    notices: Arc<Line<Notice>>,
    requests: Arc<Line<UiRequest>>,
    last_id: AtomicU64,
}

fn latest<T: Default>() -> (watch::Sender<Arc<T>>, watch::Receiver<Arc<T>>) {
    watch::channel(Arc::default())
}

impl Page {
    fn open(
        up: UnboundedSender<Bytes>,
        mut from_engine: UnboundedReceiver<Bytes>,
        device: &Device,
    ) -> Arc<dyn EngineApi> {
        let (playback_to, playback) = latest();
        let (sources_to, sources) = latest();
        let (system_to, system) = latest();
        let page = Self {
            up: up.clone(),
            slices: Slices {
                playback,
                sources,
                system,
                queue: latest().1,
                library: latest().1,
                lyrics: latest().1,
                theme: latest().1,
                home: latest().1,
                widgets: latest().1,
                downloads: latest().1,
                settings: latest().1,
                connect: latest().1,
                sound: latest().1,
            },
            frames: Arc::default(),
            answers: Arc::default(),
            notices: Line::new(),
            requests: Line::new(),
            last_id: AtomicU64::new(0),
        };
        let (frames, answers) = (page.frames.clone(), page.answers.clone());
        let (notices, requests) = (page.notices.clone(), page.requests.clone());
        tokio::spawn(async move {
            while let Some(bytes) = from_engine.recv().await {
                match rmp_serde::from_slice(&bytes).unwrap() {
                    Down::Playback(slice) => drop(playback_to.send(Arc::new(slice))),
                    Down::Sources(slice) => drop(sources_to.send(Arc::new(slice))),
                    Down::System(slice) => drop(system_to.send(Arc::new(slice))),
                    Down::Frame { instance, frame } => {
                        frames
                            .lock()
                            .unwrap()
                            .entry(instance)
                            .or_default()
                            .send_replace(Arc::new(frame));
                    }
                    Down::Answer { id, result } => {
                        if let Some(asked) = answers.lock().unwrap().remove(&id) {
                            let _ = asked.send(result);
                        }
                    }
                    Down::Notice(notice) => notices.push(notice),
                    Down::Request(request) => requests.push(request),
                }
            }
        });
        // What only the page knows about the device.
        let mut warnings = device.warnings();
        tokio::spawn(async move {
            while warnings.changed().await.is_ok() {
                let now = warnings.borrow_and_update().clone();
                send(&up, &Up::Warnings(now));
            }
        });
        Arc::new(page)
    }
}

impl EngineApi for Page {
    fn dispatch(&self, intent: Intent) {
        send(&self.up, &Up::Intent(intent));
    }
    fn next_seek_sequence(&self) -> u64 {
        // In this test one engine serves all windows.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
    fn slices(&self) -> &Slices {
        &self.slices
    }
    fn frame(&self, instance: &str) -> watch::Receiver<Arc<WidgetFrame>> {
        self.frames
            .lock()
            .unwrap()
            .entry(instance.to_owned())
            .or_default()
            .subscribe()
    }
    fn query(&self, query: Query) -> BoxFut<'static, Answer> {
        /// Tells the engine when nobody waits for the answer any more.
        struct Waiting(
            u64,
            UnboundedSender<Bytes>,
            Arc<Mutex<BTreeMap<u64, oneshot::Sender<Answer>>>>,
        );
        impl Drop for Waiting {
            fn drop(&mut self) {
                if self.2.lock().unwrap().remove(&self.0).is_some() {
                    send(&self.1, &Up::Cancel { id: self.0 });
                }
            }
        }
        let id = self.last_id.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = oneshot::channel();
        self.answers.lock().unwrap().insert(id, answer);
        send(&self.up, &Up::Ask { id, query });
        let waiting = Waiting(id, self.up.clone(), self.answers.clone());
        Box::pin(async move {
            let _waiting = waiting;
            answered
                .await
                .unwrap_or_else(|_| Err(CoreError::new(ErrorCode::Internal, "the engine is gone")))
        })
    }
    fn next_notice(&self) -> BoxFut<'static, Notice> {
        Box::pin(self.notices.clone().next())
    }
    fn next_request(&self) -> BoxFut<'static, UiRequest> {
        Box::pin(self.requests.clone().next())
    }
    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        None // samples do not cross as messages
    }
    fn mono_ms(&self) -> u64 {
        clock()
    }
}

// ---- the device ---------------------------------------------------------------------------------------------

/// On the page's side it is the real one. The engine has one too, which messages keep up to date.
struct Device {
    network: watch::Sender<Network>,
    battery: watch::Sender<Option<Battery>>,
    warnings: watch::Sender<Vec<SystemWarning>>,
}

impl Device {
    fn new() -> Self {
        Self {
            network: watch::Sender::default(),
            battery: watch::Sender::default(),
            warnings: watch::Sender::default(),
        }
    }
}

struct NoKeychain;

fn not_here<T: 'static>() -> BoxFut<'static, Result<T, CoreError>> {
    Box::pin(async { Err(CoreError::new(ErrorCode::Unsupported, "not in this test")) })
}

impl SecretStore for NoKeychain {
    fn get<'a>(&'a self, _: &'a str) -> BoxFut<'a, Result<Option<Secret>, CoreError>> {
        not_here()
    }
    fn set<'a>(&'a self, _: &'a str, _: &'a Secret) -> BoxFut<'a, Result<(), CoreError>> {
        not_here()
    }
    fn delete<'a>(&'a self, _: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        not_here()
    }
}

impl Platform for Device {
    fn dirs(&self) -> Dirs {
        Dirs {
            data: "data".into(),
            cache: "cache".into(),
            logs: "logs".into(),
        }
    }
    fn device_name(&self) -> String {
        "Test".into()
    }
    fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::new(NoKeychain)
    }
    fn network(&self) -> watch::Receiver<Network> {
        self.network.subscribe()
    }
    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        self.battery.subscribe()
    }
    fn utc_offset_min(&self, _: UnixMs) -> i32 {
        60
    }
    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        self.warnings.subscribe()
    }
    fn read_chosen<'a>(&'a self, _: &'a str, _: u64) -> BoxFut<'a, Result<Bytes, CoreError>> {
        not_here()
    }
}

// ---- the side of the engine ---------------------------------------------------------------------------------

fn notice(key: &str) -> Notice {
    Notice {
        level: NoticeLevel::Info,
        key: key.into(),
        args: BTreeMap::new(),
        action: None,
    }
}

async fn engine(mut from_page: UnboundedReceiver<Bytes>, down: UnboundedSender<Bytes>) {
    let device = Arc::new(Device::new());
    let platform: Arc<dyn Platform> = device.clone();
    let mut warnings = platform.warnings();
    let (mut playback, mut drawn) = (PlaybackSlice::default(), 0);
    send(&down, &Down::Notice(notice("before the first screen")));
    send(&down, &Down::Request(UiRequest::Raise));
    loop {
        let message = tokio::select! {
            bytes = from_page.recv() => match bytes {
                Some(bytes) => rmp_serde::from_slice(&bytes).unwrap(),
                None => return,
            },
            _ = warnings.changed() => {
                let warnings = warnings.borrow_and_update().clone();
                send(&down, &Down::System(SystemSlice { warnings, ..Default::default() }));
                continue;
            }
        };
        match message {
            Up::Intent(Intent::Source(SourceIntent::Add { config, secret })) => {
                let right = secret.is_some_and(|secret| secret.expose() == "hunter2");
                let state = if right {
                    SourceState::Idle
                } else {
                    SourceState::NeedsLogin
                };
                let status = SourceStatus {
                    config,
                    state,
                    tracks: 0,
                    last_sync_at: None,
                    capabilities: Capabilities::INDEXABLE | Capabilities::LIKES,
                };
                send(
                    &down,
                    &Down::Sources(SourcesSlice {
                        sources: vec![status],
                        ..Default::default()
                    }),
                );
            }
            Up::Intent(Intent::Playback(PlaybackIntent::SetVolume { value })) => {
                playback.dsp.volume = value;
                send(&down, &Down::Playback(playback.clone()));
            }
            Up::Intent(Intent::Playback(PlaybackIntent::Next)) => {
                send(&down, &Down::Notice(notice("between two screens")));
                send(
                    &down,
                    &Down::Request(UiRequest::Browse {
                        url: Private::new("https://example.com"),
                        ask: true,
                    }),
                );
            }
            Up::Intent(Intent::Widget(WidgetIntent::Mount { instance, width, .. })) => {
                drawn += 1;
                let root = Node {
                    block: Block::Emblem { size: width },
                    ..Default::default()
                };
                send(
                    &down,
                    &Down::Frame {
                        instance,
                        frame: WidgetFrame { root, revision: drawn },
                    },
                );
            }
            Up::Intent(other) => panic!("not in this test: {other:?}"),
            Up::Ask {
                id,
                query: Query::TestSource { config, secret },
            } => {
                let result = if secret.is_some_and(|s| s.expose() == "demo-only") {
                    Ok(QueryResult::SourceHealth(Health {
                        latency_ms: 1,
                        server_name: config.name,
                        server_version: None,
                        capabilities: Capabilities::INDEXABLE,
                        warning: None,
                    }))
                } else {
                    Err(CoreError::new(ErrorCode::Unauthorized, "incorrect password"))
                };
                send(&down, &Down::Answer { id, result });
            }
            Up::Ask {
                id,
                query: Query::Stats { .. },
            } => {
                let result = Ok(QueryResult::Stats(StatsReport {
                    plays: 7,
                    ..Default::default()
                }));
                send(&down, &Down::Answer { id, result });
            }
            Up::Ask {
                id,
                query: Query::Album { .. },
            } => {
                let result = Err(CoreError::new(ErrorCode::NotFound, "no such album"));
                send(&down, &Down::Answer { id, result });
            }
            Up::Ask { .. } => {} // takes for ever
            Up::Cancel { id } => send(&down, &Down::Notice(notice(&format!("cancelled {id}")))),
            Up::Warnings(warnings) => drop(device.warnings.send(warnings)),
        }
    }
}

// ---- the test -----------------------------------------------------------------------------------------------

/// Lets everything else go on until it has nothing left to do.
async fn settle() {
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
}

/// Whether a future still has nothing to say. Drops it.
async fn silent<T>(future: BoxFut<'static, T>) -> bool {
    tokio::select! {
        biased;
        _ = future => false,
        () = settle() => true,
    }
}

#[tokio::test]
async fn the_whole_engine_can_cross() {
    // The browser platform can hold single-threaded handles across an await.
    #[cfg(target_family = "wasm")]
    tokio::task::LocalSet::new().run_until(exercise_bridge()).await;
    #[cfg(not(target_family = "wasm"))]
    exercise_bridge().await;
}

async fn exercise_bridge() {
    let (up, from_page) = unbounded_channel();
    let (down, from_engine) = unbounded_channel();
    #[cfg(not(target_family = "wasm"))]
    tokio::spawn(engine(from_page, down));
    #[cfg(target_family = "wasm")]
    tokio::task::spawn_local(engine(from_page, down));
    settle().await; // the engine is there long before the first screen
    let device = Device::new();
    let page = Page::open(up, from_engine, &device);

    // An intent with a secret arrives, a slice comes back.
    let config = SourceConfig {
        id: SourceId(0),
        kind: SourceKind::Subsonic,
        name: "Home".into(),
        enabled: true,
        priority: 0,
        base_url: Some("https://music.example".into()),
        username: Some("me".into()),
        options: serde_json::json!({}),
    };
    let secret = Some(Secret::new("hunter2"));
    page.dispatch(Intent::Source(SourceIntent::Add {
        config: config.clone(),
        secret,
    }));
    let mut sources = page.slices().sources.clone();
    let source = sources
        .wait_for(|slice| !slice.sources.is_empty())
        .await
        .unwrap()
        .sources[0]
        .clone();
    assert_eq!(
        (source.config, source.state),
        (config.clone(), SourceState::Idle),
        "the secret did not arrive"
    );

    page.dispatch(Intent::Playback(PlaybackIntent::SetVolume { value: 0.25 }));
    let mut playback = page.slices().playback.clone();
    playback.wait_for(|slice| slice.dsp.volume == 0.25).await.unwrap();

    // Every tile has its own stream, there before its widget is.
    let (mut frame, other) = (page.frame("clock"), page.frame("news"));
    assert_eq!(**frame.borrow(), WidgetFrame::default());
    for width in [20.0, 40.0] {
        let (instance, id) = ("clock".into(), WidgetId("clock".into()));
        page.dispatch(Intent::Widget(WidgetIntent::Mount {
            instance,
            id,
            width,
            height: 10.0,
            config: ().into(),
        }));
    }
    let last = frame.wait_for(|frame| frame.revision == 2).await.unwrap().clone();
    assert_eq!(last.root.block, Block::Emblem { size: 40.0 });
    assert_eq!(other.borrow().revision, 0);

    // A query answers, fails, is cancelled.
    let Ok(QueryResult::Stats(stats)) = page
        .query(Query::Stats {
            range: StatsRange::Week,
        })
        .await
    else {
        panic!()
    };
    assert_eq!(stats.plays, 7);
    let error = page.query(Query::Album { id: AlbumId(1) }).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(
        silent(page.query(Query::Search {
            text: "forever".into(),
            limit: 10
        }))
        .await
    );

    // Each notice and request once: from before the first screen, and from between two screens.
    assert_eq!(page.next_notice().await.key, "before the first screen");
    assert_eq!(page.next_request().await, UiRequest::Raise);
    assert_eq!(page.next_notice().await.key, "cancelled 2");
    assert!(silent(page.next_notice()).await && silent(page.next_request()).await);
    page.dispatch(Intent::Playback(PlaybackIntent::Next));
    settle().await;
    assert_eq!(page.next_notice().await.key, "between two screens");
    assert!(matches!(page.next_request().await, UiRequest::Browse { ask: true, .. }));
    assert!(silent(page.next_notice()).await && silent(page.next_request()).await);

    // Two tests get separate answers even when the second caller collects its result first.
    let wrong = page.query(Query::TestSource {
        config: config.clone(),
        secret: None,
    });
    let right = page.query(Query::TestSource {
        config,
        secret: Some(Secret::new("demo-only")),
    });
    let QueryResult::SourceHealth(health) = right.await.unwrap() else {
        panic!("wrong reply")
    };
    assert_eq!(health.server_name, "Home");
    assert_eq!(wrong.await.unwrap_err().code, ErrorCode::Unauthorized);
    let first = page.next_seek_sequence();
    assert!(first > 0 && page.next_seek_sequence() > first);

    // The page notices something about the device, the engine tells every screen.
    device.warnings.send(vec![SystemWarning::StorageMayBeCleared]).unwrap();
    let mut system = page.slices().system.clone();
    let slice = system
        .wait_for(|slice| !slice.warnings.is_empty())
        .await
        .unwrap()
        .clone();
    assert_eq!(slice.warnings, [SystemWarning::StorageMayBeCleared]);
}

/// A seek bar by the rule of `04-engine.md`: it keeps the chosen time until a slice knows of the choice.
#[derive(Default)]
struct SeekBar {
    chosen: Option<(u32, u64, u64)>,
}

impl SeekBar {
    fn let_go(&mut self, ms: u32, sequence: u64, slice: &PlaybackSlice) -> PlaybackIntent {
        self.chosen = Some((ms, sequence, slice.play));
        PlaybackIntent::SeekTo {
            ms,
            play: slice.play,
            sequence,
        }
    }
    fn shows(&mut self, slice: &PlaybackSlice, now: u64) -> u32 {
        match self.chosen {
            Some((ms, sequence, play)) if slice.play == play && slice.seek_sequence < sequence => ms,
            _ => {
                self.chosen = None;
                slice.position_at(now)
            }
        }
    }
}

#[test]
fn an_old_slice_cannot_pull_the_time_back() {
    let slice = |position_ms, at_mono_ms, seek_sequence| PlaybackSlice {
        status: PlayStatus::Playing,
        play: 1,
        duration_ms: 240_000,
        position_ms,
        at_mono_ms,
        seek_sequence,
        ..Default::default()
    };
    let start = slice(10_000, 0, 0);
    let mut bar = SeekBar::default();
    assert_eq!(bar.shows(&start, 500), 10_500);

    // Two releases during a single clock tick still get different sequence numbers.
    bar.let_go(60_000, 1, &start);
    bar.let_go(90_000, 2, &start);
    assert_eq!(bar.shows(&slice(11_000, 1_000, 0), 1_150), 90_000, "from before both");
    assert_eq!(
        bar.shows(&slice(60_000, 1_050, 1), 1_200),
        90_000,
        "knows only the first"
    );
    assert_eq!(bar.shows(&slice(90_000, 1_150, 2), 1_250), 90_100, "knows both");

    bar.let_go(200_000, 3, &start);
    let next_song = PlaybackSlice {
        play: 2,
        ..slice(0, 2_100, 0)
    };
    assert_eq!(bar.shows(&next_song, 2_300), 200, "another song started meanwhile");
}

#[test]
fn position_follows_speed_and_stops_at_the_end() {
    let mut slice = PlaybackSlice {
        position_ms: 1_000,
        at_mono_ms: 5_000,
        duration_ms: 10_000,
        ..Default::default()
    };
    assert_eq!(slice.position_at(9_000), 1_000, "nothing plays");
    slice.status = PlayStatus::Playing;
    slice.dsp.speed = 1.5;
    assert_eq!(slice.position_at(9_000), 7_000);
    assert_eq!(slice.position_at(90_000), 10_000);
    assert_eq!(slice.position_at(4_000), 1_000, "a clock that is a little behind");
}
