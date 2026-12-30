//! Folders and search results, driven with the fake engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use au_contracts::audio::{PcmTap, Span};
use au_contracts::engine::{
    DownloadIntent, EngineApi, FolderEntry, FolderPage, Intent, LibraryIntent, LibrarySlice, LiveHit, LyricHit, Notice,
    PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, PlaylistIntent, Quality, Query, QueryResult, QueueIntent,
    RecentItem, RecentKind, SearchHits, SettingKey, SettingsIntent, SettingsSlice, Slices, SourceState, SourceStatus,
    SourcesSlice, Start, TrackPage, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, ArtistId, PlaylistId, SourceId, TrackId};
use au_contracts::model::{
    Album, AlbumRef, Artist, ArtistRef, AudioFormat, Codec, Playlist, PlaylistKind, ReplayGain, SyncState, Track,
    TrackState, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, RemoteTrack, SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::WidgetFrame;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, home, set_theme, t};
use au_ui_library::folders::FOLDER_PAGE;
use au_ui_library::search::SEARCH_LIMIT;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, AppContext as _, Context, ElementId, Entity, IntoElement, ParentElement as _, Render, Styled,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use serde_json::{Value, json};
use tokio::sync::{oneshot, watch};

struct Host {
    ui: UiCx,
    page: AnyView,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.page.clone())
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<dyn EngineApi>, route: Route) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let mut host = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_library::register(&mut registry);
        registry.install(cx);
        let page = Registry::open(route.clone(), &ui, window, cx);
        let built = cx.new(|_| Host { ui, page });
        host = Some(built.clone());
        Root::new(built, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    (host.expect("a view was opened"), cx)
}

fn tree(cx: &mut VisualTestContext) -> Value {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("there is a tree");
    serde_json::from_str(&json).expect("the tree is JSON")
}

fn named(tree: &Value, role: &str, label: &str) -> bool {
    tree["nodes"]
        .as_object()
        .map(|nodes| {
            nodes.values().any(|node| {
                node["aria"]["role"].as_str() == Some(role) && node["aria"]["label"].as_str() == Some(label)
            })
        })
        .unwrap_or(false)
}

fn toggled(tree: &Value, label: &str) -> Option<String> {
    tree["nodes"].as_object()?.values().find_map(|node| {
        if node["aria"]["role"].as_str() == Some("Button") && node["aria"]["label"].as_str() == Some(label) {
            node["aria"]["toggled"].as_str().map(str::to_owned)
        } else {
            None
        }
    })
}

fn has_text(tree: &Value, text: &str) -> bool {
    tree.to_string().contains(text)
}

fn selected(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<bool> {
    cx.update(|window, _| window.try_find(id).and_then(|row| row.selected()))
}

fn present(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
    cx.update(|window, _| window.try_find(id).is_some())
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn right_click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.right_click(id, cx));
    frame(cx);
    frame(cx);
}

fn key(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frame(cx);
}

fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    frame(cx);
}

fn pack(high: i64, low: u32) -> u64 {
    ((high as u64) << 32) | u64::from(low)
}

fn source_status(id: i64, name: &str, capabilities: Capabilities, enabled: bool) -> SourceStatus {
    SourceStatus {
        config: SourceConfig {
            id: SourceId(id),
            kind: SourceKind::Jellyfin,
            name: name.to_owned(),
            enabled,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        },
        state: SourceState::Idle,
        tracks: 0,
        last_sync_at: None,
        capabilities,
    }
}

fn track(id: i64, title: &str) -> Track {
    Track {
        id: TrackId(id),
        title: title.to_owned(),
        artists: vec![ArtistRef {
            id: ArtistId(id + 100),
            name: format!("Artist {id}"),
        }],
        album: Some(AlbumRef {
            id: AlbumId(id + 1000),
            title: format!("Album {id}"),
        }),
        disc_no: None,
        track_no: None,
        year: Some(2024),
        genres: Vec::new(),
        duration_ms: 184_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn liked(mut track: Track) -> Track {
    track.state.liked = true;
    track
}

fn album(id: i64, title: &str) -> Album {
    Album {
        id: AlbumId(id),
        title: title.to_owned(),
        artist: Some(ArtistRef {
            id: ArtistId(id),
            name: format!("Artist {id}"),
        }),
        year: Some(2024),
        cover: None,
        track_count: 10,
        duration_ms: 1_800_000,
        compilation: false,
        added_at: 0,
    }
}

fn artist(id: i64, name: &str) -> Artist {
    Artist {
        id: ArtistId(id),
        name: name.to_owned(),
        album_count: 2,
        track_count: 20,
        cover: None,
    }
}

fn playlist(id: i64, name: &str) -> Playlist {
    Playlist {
        id: PlaylistId(id),
        name: name.to_owned(),
        kind: PlaylistKind::Manual,
        track_count: 3,
        duration_ms: 600_000,
        cover: None,
        source: None,
        sync: SyncState::LocalOnly,
        updated_at: 0,
        rules: None,
    }
}

fn remote(item: &str, title: &str, cover_key: Option<&str>) -> RemoteTrack {
    RemoteTrack {
        item: item.to_owned(),
        title: title.to_owned(),
        artists: vec!["Remote Artist".to_owned()],
        album: Some("Remote Album".to_owned()),
        album_artist: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 200_000,
        format: AudioFormat {
            codec: Codec::Opus,
            sample_rate_hz: Some(48_000),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(160),
        },
        size_bytes: None,
        path: None,
        cover_key: cover_key.map(str::to_owned),
        mbid_recording: None,
        mbid_album: None,
        gain: ReplayGain::default(),
        liked: None,
        rating: None,
        play_count: None,
        last_played_at: None,
        added_at: None,
        modified_at: None,
        compilation: None,
    }
}

fn folder_entry(name: &str, path: &str, tracks: u32) -> FolderEntry {
    FolderEntry {
        name: name.to_owned(),
        path: path.to_owned(),
        tracks,
    }
}

fn answer_folder(
    engine: &FakeEngine,
    source: SourceId,
    path: &str,
    folders: Vec<FolderEntry>,
    tracks: Vec<Track>,
    total: u32,
) {
    engine.answer(
        Query::Folder {
            source,
            path: path.to_owned(),
            offset: 0,
            limit: FOLDER_PAGE,
        },
        QueryResult::Folder(FolderPage {
            path: path.to_owned(),
            parent: None,
            folders,
            tracks: TrackPage {
                items: tracks,
                total,
                offset: 0,
            },
        }),
    );
}

fn answer_search(engine: &FakeEngine, text: &str, hits: SearchHits) {
    engine.answer(
        Query::Search {
            text: text.to_owned(),
            limit: SEARCH_LIMIT,
        },
        QueryResult::Search(hits),
    );
}

fn answer_live(engine: &FakeEngine, source: SourceId, text: &str, hits: Vec<LiveHit>) {
    engine.answer(
        Query::SearchSource {
            source,
            text: text.to_owned(),
            limit: SEARCH_LIMIT,
        },
        QueryResult::Live(hits),
    );
}

fn search_route(text: Option<&str>) -> Route {
    Route {
        kind: RouteKind::Search,
        id: None,
        text: text.map(str::to_owned),
    }
}

fn search_setting(value: Value) -> SettingsSlice {
    SettingsSlice {
        values: Arc::new(BTreeMap::from([(SettingKey::Ui("search".into()), value)])),
        logins: Vec::new(),
    }
}

fn recent_intent(recent: &[&str]) -> Intent {
    Intent::Settings(SettingsIntent::Set {
        key: SettingKey::Ui("search".into()),
        value: json!({ "recent": recent }),
    })
}

fn settings_intents(engine: &FakeEngine) -> Vec<Intent> {
    engine
        .intents()
        .into_iter()
        .filter(|intent| matches!(intent, Intent::Settings(_)))
        .collect()
}

type PendingAnswer = oneshot::Sender<Result<QueryResult, CoreError>>;

/// The engine of the debounce and live tests: answers come only when the test sends them.
struct SlowEngine {
    inner: Arc<FakeEngine>,
    asked: Mutex<Vec<Query>>,
    search: Mutex<Vec<(String, PendingAnswer)>>,
    live: Mutex<Vec<(SourceId, String, PendingAnswer)>>,
}

impl SlowEngine {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeEngine::new(),
            asked: Mutex::new(Vec::new()),
            search: Mutex::new(Vec::new()),
            live: Mutex::new(Vec::new()),
        })
    }

    fn set_sources(&self, sources: SourcesSlice) {
        self.inner.set_sources(sources);
    }

    fn prepare(&self, query: Query, result: QueryResult) {
        self.inner.answer(query, result);
    }

    fn intents(&self) -> Vec<Intent> {
        self.inner.intents()
    }

    fn asked(&self) -> Vec<Query> {
        self.asked.lock().expect("lock").clone()
    }

    fn search_texts(&self) -> Vec<String> {
        self.asked()
            .into_iter()
            .filter_map(|query| match query {
                Query::Search { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }

    fn answer_search(&self, text: &str, hits: SearchHits) {
        let sender = {
            let mut pending = self.search.lock().expect("lock");
            let index = pending
                .iter()
                .position(|(waiting, _)| waiting.as_str() == text)
                .expect("a search is waiting");
            pending.remove(index).1
        };
        let _ = sender.send(Ok(QueryResult::Search(hits)));
    }

    fn answer_live(&self, source: SourceId, text: &str, answer: Result<Vec<LiveHit>, CoreError>) {
        let sender = {
            let mut pending = self.live.lock().expect("lock");
            let index = pending
                .iter()
                .position(|(waiting_source, waiting_text, _)| {
                    *waiting_source == source && waiting_text.as_str() == text
                })
                .expect("a live search is waiting");
            pending.remove(index).2
        };
        let _ = sender.send(answer.map(QueryResult::Live));
    }
}

impl EngineApi for SlowEngine {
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

    fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.asked.lock().expect("lock").push(query.clone());
        match query {
            Query::Search { text, .. } => {
                let (sender, receiver) = oneshot::channel();
                self.search.lock().expect("lock").push((text, sender));
                Box::pin(async move {
                    receiver
                        .await
                        .unwrap_or_else(|_| Err(CoreError::new(ErrorCode::Internal, "the test dropped the answer")))
                })
            }
            Query::SearchSource { source, text, .. } => {
                let (sender, receiver) = oneshot::channel();
                self.live.lock().expect("lock").push((source, text, sender));
                Box::pin(async move {
                    receiver
                        .await
                        .unwrap_or_else(|_| Err(CoreError::new(ErrorCode::Internal, "the test dropped the answer")))
                })
            }
            other => self.inner.query(other),
        }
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

#[gpui_kit::test]
fn folder_breadcrumb_navigation(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let source = SourceId(1);
    answer_folder(
        &engine,
        source,
        "",
        vec![folder_entry("Music", "Music", 1)],
        Vec::new(),
        0,
    );
    answer_folder(
        &engine,
        source,
        "Music",
        vec![folder_entry("Rock", "Music/Rock", 2)],
        Vec::new(),
        0,
    );
    answer_folder(&engine, source, "Music/Rock", Vec::new(), Vec::new(), 0);
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Folders,
            id: Some(1),
            text: None,
        },
    );
    assert!(named(&tree(cx), "Button", &t!("find.folder-root")));
    assert!(present(cx, ("folder-row", 0usize)));

    click(cx, ("folder-row", 0usize));
    let shown = tree(cx);
    assert!(named(&shown, "Button", &t!("find.folder-root")));
    assert!(named(&shown, "Button", "Music"));
    assert!(!present(cx, ("crumb", 2usize)));
    assert!(present(cx, ("folder-row", 0usize)));

    click(cx, ("folder-row", 0usize));
    let shown = tree(cx);
    assert!(named(&shown, "Button", "Music"));
    assert!(named(&shown, "Button", "Rock"));
    assert!(present(cx, ("crumb", 2usize)));
    assert_eq!(last_folder(&engine).as_deref(), Some("Music/Rock"));

    click(cx, ("crumb", 1usize));
    let shown = tree(cx);
    assert!(named(&shown, "Button", "Music"));
    assert!(!named(&shown, "Button", "Rock"));
    assert!(!present(cx, ("crumb", 2usize)));
    assert_eq!(last_folder(&engine).as_deref(), Some("Music"));

    click(cx, "folder-back");
    assert!(named(&tree(cx), "Button", "Rock"));
    assert_eq!(
        last_folder(&engine).as_deref(),
        Some("Music/Rock"),
        "back returns to the folder before the breadcrumb"
    );

    click(cx, "folder-back");
    let shown = tree(cx);
    assert!(named(&shown, "Button", "Music"));
    assert!(!named(&shown, "Button", "Rock"));
    assert_eq!(last_folder(&engine).as_deref(), Some("Music"));

    click(cx, "folder-forward");
    assert!(named(&tree(cx), "Button", "Rock"));
    assert_eq!(last_folder(&engine).as_deref(), Some("Music/Rock"));

    click(cx, "folder-forward");
    assert!(!named(&tree(cx), "Button", "Rock"));
    assert_eq!(last_folder(&engine).as_deref(), Some("Music"));
}

fn last_folder(engine: &FakeEngine) -> Option<String> {
    engine.asked().into_iter().rev().find_map(|query| match query {
        Query::Folder { path, .. } => Some(path),
        _ => None,
    })
}

#[gpui_kit::test]
fn play_folder_recursively(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let source = SourceId(1);
    answer_folder(
        &engine,
        source,
        "",
        vec![folder_entry("Album", "Album", 2)],
        Vec::new(),
        0,
    );
    answer_folder(
        &engine,
        source,
        "Album",
        Vec::new(),
        vec![track(1, "Song One"), track(2, "Song Two")],
        2,
    );
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Folders,
            id: Some(1),
            text: None,
        },
    );

    right_click(cx, ("folder-row", 0usize));
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source: SourceId(1),
                path: "Album".into(),
            },
            start: Start::First,
            shuffle: None,
        })),
        "a folder in the list plays everything below it"
    );

    click(cx, ("folder-row", 0usize));
    frame(cx);
    frame(cx);
    assert!(present(cx, ("folder-track", 1u64)));
    assert!(present(cx, ("folder-track", 2u64)));

    click(cx, "folder-play");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source: SourceId(1),
                path: "Album".into(),
            },
            start: Start::First,
            shuffle: None,
        })),
        "Play all plays the whole folder"
    );

    cx.update(|window, cx| window.double_click(("folder-track", 1u64), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source: SourceId(1),
                path: "Album".into(),
            },
            start: Start::Song { id: TrackId(1) },
            shuffle: None,
        })),
        "playing a song in a folder starts there and keeps the folder as the queue"
    );
}

#[gpui_kit::test]
fn indexed_search_is_immediate_and_only_live_sources_wait(cx: &mut TestAppContext) {
    let engine = SlowEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![
            source_status(1, "Indexed", Capabilities::INDEXABLE | Capabilities::LIVE_SEARCH, true),
            source_status(10, "Online", Capabilities::LIVE_SEARCH, true),
        ],
        ..Default::default()
    });
    let live = || {
        engine
            .asked()
            .into_iter()
            .filter_map(|q| match q {
                Query::SearchSource { source, text, .. } => Some((source, text)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Search,
            id: None,
            text: None,
        },
    );
    click(cx, "search-input");

    cx.simulate_input("a");
    frame(cx);
    assert_eq!(engine.search_texts(), ["a"]);
    wait(cx, 180);
    assert!(live().is_empty());
    cx.simulate_input("b");
    frame(cx);
    assert_eq!(engine.search_texts(), ["a", "ab"]);
    wait(cx, 180);
    assert!(live().is_empty());
    cx.simulate_input("c");
    frame(cx);
    assert_eq!(engine.search_texts(), ["a", "ab", "abc"]);

    engine.answer_search(
        "abc",
        SearchHits {
            tracks: vec![track(30, "ABC Song")],
            ..SearchHits::default()
        },
    );
    frame(cx);
    frame(cx);
    assert!(present(cx, ("search-track", 30u64)));
    assert!(has_text(&tree(cx), "ABC Song"));
    key(cx, "down");
    key(cx, "enter");
    assert!(matches!(
        engine.intents().last(),
        Some(Intent::Queue(QueueIntent::Play { .. }))
    ));
    wait(cx, 260);
    assert!(live().is_empty());
    wait(cx, 45);
    assert_eq!(live(), [(SourceId(10), "abc".to_owned())]);

    engine.answer_search(
        "ab",
        SearchHits {
            tracks: vec![track(10, "OLD WRONG")],
            ..SearchHits::default()
        },
    );
    frame(cx);
    frame(cx);
    assert!(present(cx, ("search-track", 30u64)), "the newer answer is still shown");
    assert!(!present(cx, ("search-track", 10u64)));
    assert!(
        !has_text(&tree(cx), "OLD WRONG"),
        "the slow answer of an older text never replaces the newer one"
    );
}

#[gpui_kit::test]
fn clearing_or_disabling_a_source_cancels_pending_live_search(cx: &mut TestAppContext) {
    let engine = SlowEngine::new();
    let sources = SourcesSlice {
        sources: vec![source_status(10, "Live", Capabilities::LIVE_SEARCH, true)],
        ..Default::default()
    };
    engine.set_sources(sources.clone());
    let (_, cx) = open(cx, engine.clone(), search_route(None));
    click(cx, "search-input");
    cx.simulate_input("night");
    frame(cx);
    wait(cx, 100);
    key(cx, "escape");
    wait(cx, 350);
    assert!(engine.live.lock().unwrap().is_empty());
    click(cx, "search-input");
    cx.simulate_input("day");
    frame(cx);
    engine.set_sources(SourcesSlice::default());
    frame(cx);
    wait(cx, 350);
    assert!(engine.live.lock().unwrap().is_empty());
    engine.set_sources(sources);
    frame(cx);
    wait(cx, 310);
    assert_eq!(engine.live.lock().unwrap().len(), 1);
    click(cx, "search-input");
    key(cx, "end");
    cx.simulate_input("light");
    frame(cx);
    engine.answer_live(
        SourceId(10),
        "day",
        Ok(vec![LiveHit {
            video: true,
            track: remote("old", "Stale video", None),
            known: None,
        }]),
    );
    frame(cx);
    assert!(!has_text(&tree(cx), "Stale video"));
}

#[gpui_kit::test]
fn live_sources_answer_one_by_one(cx: &mut TestAppContext) {
    let engine = SlowEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![
            source_status(1, "Library", Capabilities::INDEXABLE, true),
            source_status(10, "Jellyfin Box", Capabilities::LIVE_SEARCH, true),
            source_status(11, "Subsonic Box", Capabilities::LIVE_SEARCH, true),
        ],
        ..Default::default()
    });
    engine.prepare(Query::Playlists, QueryResult::Playlists(vec![playlist(7, "Road")]));
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Search,
            id: None,
            text: None,
        },
    );
    // All sections with everything in them are higher than a usual window.
    cx.simulate_resize(size(px(1280.0), px(1600.0)));
    frame(cx);
    click(cx, "search-input");
    cx.simulate_input("night");
    frame(cx);
    wait(cx, 310);

    let asked = engine.asked();
    assert!(asked.iter().any(|query| matches!(
        query,
        Query::Search { text, .. } if text.as_str() == "night"
    )));
    for source in [SourceId(10), SourceId(11)] {
        assert!(
            asked.iter().any(|query| matches!(
                query,
                Query::SearchSource { source: found, text, .. } if *found == source && text.as_str() == "night"
            )),
            "source {source:?} is searched on its own"
        );
    }
    assert!(
        !asked.iter().any(|query| matches!(
            query,
            Query::SearchSource {
                source: SourceId(1),
                ..
            }
        )),
        "an indexed source is not searched a second time as a live one"
    );

    let known = liked(track(20, "Night Known"));
    let known_hit = LiveHit {
        video: false,
        track: remote("item-known", "Night Known Remote", Some("cover-known")),
        known: Some(known),
    };
    let remote_track = remote("item-remote", "Night Remote", Some("cover-remote"));
    let remote_hit = LiveHit {
        video: true,
        track: remote_track.clone(),
        known: None,
    };

    engine.answer_search(
        "night",
        SearchHits {
            tracks: vec![track(1, "Night Drive")],
            albums: vec![album(2, "Night Album")],
            artists: vec![artist(3, "Night Band")],
            playlists: vec![playlist(4, "Night Mix")],
            lyrics: vec![LyricHit {
                track: track(5, "Night Song"),
                line: "under the night sky".into(),
                start_ms: Some(12_000),
            }],
        },
    );
    frame(cx);
    frame(cx);
    assert!(present(cx, ("search-track", 1u64)));
    assert!(present(cx, ("search-album", 2u64)));
    assert!(present(cx, ("search-artist", 3u64)));
    assert!(present(cx, ("search-playlist", 4u64)));
    assert!(present(cx, ("search-lyric", pack(5, 0))));
    assert!(
        !present(cx, ("search-live", pack(10, 0))),
        "the library never waits for a live source"
    );
    let shown = tree(cx);
    assert!(has_text(&shown, "Jellyfin Box"));
    assert!(has_text(&shown, "Subsonic Box"));
    assert!(
        has_text(&shown, t!("find.searching-source", source = "Jellyfin Box").as_ref()),
        "each live source has its own section that says it is searching"
    );
    assert!(!has_text(&shown, t!("find.error-offline").as_ref()));

    engine.answer_live(SourceId(10), "night", Ok(vec![known_hit, remote_hit]));
    frame(cx);
    frame(cx);
    frame(cx);
    assert!(present(cx, ("search-live", pack(10, 0))));
    assert!(present(cx, ("search-live", pack(10, 1))));
    assert!(
        !present(cx, ("search-live", pack(11, 0))),
        "the other live source is still on its own"
    );
    let asked = engine.asked();
    for key in ["cover-known", "cover-remote"] {
        assert!(
            asked.iter().any(|query| matches!(
                query,
                Query::RemoteCover { source: SourceId(10), key: found, .. } if found.as_str() == key
            )),
            "the cover of a live result comes through RemoteCover: {key}"
        );
    }

    let like_label = t!("find.like-song", title = "Night Known").to_string();
    let shown = tree(cx);
    assert_eq!(
        toggled(&shown, &like_label).as_deref(),
        Some("True"),
        "a result the library has shows its like"
    );
    click(cx, ("search-like-live", pack(10, 0)));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![TrackId(20)]),
            on: false,
        }))
    );

    assert_eq!(toggled(&tree(cx), &like_label).as_deref(), Some("False"));
    click(cx, ("search-like-live", pack(10, 0)));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![TrackId(20)]),
            on: true,
        }))
    );

    right_click(cx, ("search-live", pack(10, 0)));
    let shown = tree(cx);
    assert!(has_text(&shown, t!("kit.menu.go-to-album").as_ref()));
    assert!(has_text(&shown, t!("kit.menu.go-to-artist").as_ref()));
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(20)]),
            start: Start::Song { id: TrackId(20) },
            shuffle: None,
        })),
        "a known live result opens the same song menu"
    );

    click(cx, ("search-like-live", pack(10, 1)));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Remote {
                source: SourceId(10),
                items: vec![remote_track.clone()],
            },
            on: true,
        })),
        "a result the library does not have yet can be liked"
    );

    right_click(cx, ("search-live", pack(10, 1)));
    assert!(has_text(&tree(cx), t!("find.remove-like").as_ref()));
    assert!(has_text(&tree(cx), t!("kit.menu.add-to-queue").as_ref()));
    key(cx, "down down down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Append {
            what: PlayTarget::Remote {
                source: SourceId(10),
                items: vec![remote_track.clone()],
            },
        })),
        "a remote result can be added to the queue"
    );

    right_click(cx, ("search-live", pack(10, 1)));
    key(cx, "down down down down down");
    key(cx, "right");
    // Skip "New playlist…" (first submenu entry) to select the existing playlist.
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::Add {
            id: PlaylistId(7),
            what: PlayTarget::Remote {
                source: SourceId(10),
                items: vec![remote_track.clone()],
            },
        })),
        "a remote result can be added to a playlist"
    );

    right_click(cx, ("search-live", pack(10, 1)));
    key(cx, "down down down down down down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::Add {
            what: PlayTarget::Remote {
                source: SourceId(10),
                items: vec![remote_track.clone()],
            },
            quality: Quality::Original,
        })),
        "a remote result can be downloaded"
    );

    engine.answer_live(
        SourceId(11),
        "night",
        Err(CoreError::new(ErrorCode::Offline, "the test is offline")),
    );
    frame(cx);
    frame(cx);
    let shown = tree(cx);
    assert!(
        has_text(&shown, t!("find.error-offline").as_ref()),
        "a source that cannot answer says why not"
    );
    assert!(!present(cx, ("search-live", pack(11, 0))));
    assert!(present(cx, ("search-live", pack(10, 0))));
    assert!(present(cx, ("search-track", 1u64)));

    click(cx, ("search-filter-source", 10u64));
    let shown = tree(cx);
    assert!(has_text(&shown, "Jellyfin Box (1)"));
    assert!(has_text(&shown, "Videos (1)"));
    assert!(present(cx, ("search-live", pack(10, 1))));
}

#[gpui_kit::test]
fn sections_and_keyboard(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![source_status(10, "Remote Box", Capabilities::LIVE_SEARCH, true)],
        ..Default::default()
    });
    answer_search(
        &engine,
        "night",
        SearchHits {
            tracks: vec![track(1, "Night Drive")],
            albums: vec![album(2, "Night Album")],
            artists: vec![artist(3, "Night Artist")],
            playlists: vec![playlist(4, "Night Playlist")],
            lyrics: vec![LyricHit {
                track: track(5, "Night Song"),
                line: "night line".into(),
                start_ms: Some(9_000),
            }],
        },
    );
    let remote_track = remote("item-1", "Night Remote", None);
    answer_live(
        &engine,
        SourceId(10),
        "night",
        vec![LiveHit {
            video: false,
            track: remote_track.clone(),
            known: None,
        }],
    );
    let (host, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Search,
            id: None,
            text: Some("night".into()),
        },
    );
    wait(cx, 310);
    frame(cx);
    click(cx, "search-input");

    key(cx, "down");
    assert_eq!(selected(cx, ("search-track", 1u64)), Some(true));
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(1)]),
            start: Start::Song { id: TrackId(1) },
            shuffle: None,
        })),
        "Enter on a song plays it"
    );

    key(cx, "down");
    assert_eq!(selected(cx, ("search-track", 1u64)), Some(false));
    assert_eq!(selected(cx, ("search-album", 2u64)), Some(true));
    key(cx, "enter");
    assert_eq!(
        cx.read(|cx| host.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(2),
            text: None,
        },
        "Enter on an album opens it"
    );

    key(cx, "down");
    assert_eq!(selected(cx, ("search-artist", 3u64)), Some(true));
    key(cx, "enter");
    assert_eq!(
        cx.read(|cx| host.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Artist,
            id: Some(3),
            text: None,
        }
    );

    key(cx, "down");
    assert_eq!(selected(cx, ("search-playlist", 4u64)), Some(true));
    key(cx, "enter");
    assert_eq!(
        cx.read(|cx| host.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Playlist,
            id: Some(4),
            text: None,
        }
    );

    key(cx, "down");
    assert_eq!(selected(cx, ("search-lyric", pack(5, 0))), Some(true));
    key(cx, "down");
    assert_eq!(selected(cx, ("search-lyric", pack(5, 0))), Some(false));
    assert_eq!(selected(cx, ("search-live", pack(10, 0))), Some(true));
    assert_eq!(
        cx.read(|cx| host.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Playlist,
            id: Some(4),
            text: None,
        },
        "moving the selection does not open anything"
    );

    key(cx, "up");
    assert_eq!(selected(cx, ("search-lyric", pack(5, 0))), Some(true));
    assert_eq!(selected(cx, ("search-live", pack(10, 0))), Some(false));
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Remote {
                source: SourceId(10),
                items: vec![remote_track],
            },
            start: Start::First,
            shuffle: None,
        })),
        "Enter on a live result plays it"
    );
}

#[gpui_kit::test]
fn lyric_hit_seeks(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    answer_search(
        &engine,
        "night",
        SearchHits {
            lyrics: vec![LyricHit {
                track: track(5, "Night Song"),
                line: "under the night sky".into(),
                start_ms: Some(12_345),
            }],
            ..SearchHits::default()
        },
    );
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Search,
            id: None,
            text: Some("night".into()),
        },
    );
    wait(cx, 41);
    frame(cx);
    assert!(has_text(&tree(cx), "under the night sky"));
    click(cx, "search-input");
    key(cx, "down");
    assert_eq!(selected(cx, ("search-lyric", pack(5, 0))), Some(true));

    key(cx, "enter");
    assert_eq!(
        engine.intents(),
        vec![
            recent_intent(&["night"]),
            Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(vec![TrackId(5)]),
                start: Start::Bookmark { ms: 12_345 },
                shuffle: None,
            })
        ],
        "choosing a timed line starts directly at its timestamp"
    );

    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        play: 9,
        track: Some(track(5, "Night Song")),
        duration_ms: 184_000,
        loop_range: Some(Span {
            start_ms: 1_000,
            end_ms: 4_000,
        }),
        ..PlaybackSlice::default()
    });
    frame(cx);
    frame(cx);
    assert_eq!(
        engine.intents().len(),
        2,
        "the search page must not issue a second seek after playback starts"
    );

    key(cx, "enter");
    assert_eq!(
        &engine.intents()[2..],
        &[
            Intent::Playback(PlaybackIntent::SetLoop { range: None }),
            Intent::Queue(QueueIntent::Play {
                what: PlayTarget::Tracks(vec![TrackId(5)]),
                start: Start::Bookmark { ms: 12_345 },
                shuffle: None,
            }),
        ],
        "a timed line on the current song leaves the old loop before seeking"
    );
}

#[gpui_kit::test]
fn recent_searches_are_kept_and_repeat(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 3,
        ..LibrarySlice::default()
    });
    engine.set_settings(search_setting(json!({ "recent": ["Beta", "alpha"] })));
    answer_search(
        &engine,
        "alpha",
        SearchHits {
            tracks: vec![track(1, "Alpha Song")],
            ..SearchHits::default()
        },
    );
    let (_, cx) = open(cx, engine.clone(), search_route(None));
    let shown = tree(cx);
    assert!(named(&shown, "Button", "Beta"));
    assert!(named(&shown, "Button", "alpha"));
    assert!(present(cx, ("search-browse", 0usize)), "there are ways to browse");
    assert!(has_text(&shown, t!("find.your-library").as_ref()));
    assert!(present(cx, "search-add-source"));

    click(cx, ("search-recent", 1usize));
    wait(cx, 41);
    assert!(present(cx, ("search-track", 1u64)), "a recent search is made again");
    click(cx, ("search-track", 1u64));
    assert!(
        settings_intents(&engine).is_empty(),
        "to look at a result is not yet to use it"
    );
    cx.update(|window, cx| window.double_click(("search-track", 1u64), cx));
    frame(cx);
    assert_eq!(
        settings_intents(&engine),
        vec![recent_intent(&["alpha", "Beta"])],
        "a search whose result was played comes to the front"
    );

    click(cx, "search-input");
    key(cx, "escape");
    cx.simulate_input("BETA");
    frame(cx);
    wait(cx, 41);
    assert_eq!(settings_intents(&engine).len(), 1, "letters alone are not remembered");
    key(cx, "enter");
    assert_eq!(
        settings_intents(&engine).last(),
        Some(&recent_intent(&["BETA", "alpha"])),
        "Enter remembers a text, and the same one in other letters goes"
    );

    key(cx, "escape");
    let shown = tree(cx);
    assert!(named(&shown, "Button", "BETA"));
    assert!(!named(&shown, "Button", "Beta"));
    click(cx, "search-recent-clear");
    assert_eq!(settings_intents(&engine).last(), Some(&recent_intent(&[])));
    assert!(!present(cx, ("search-recent", 0usize)));
    assert!(!present(cx, "search-recent-clear"), "without any, the part is gone");

    let many: Vec<String> = (0..12).map(|number| format!("text {number}")).collect();
    engine.set_settings(search_setting(json!({ "recent": many })));
    frame(cx);
    assert!(present(cx, ("search-recent", 9usize)));
    assert!(!present(cx, ("search-recent", 10usize)), "ten are enough");

    engine.set_settings(search_setting(json!({ "recent": 5 })));
    frame(cx);
    assert!(
        !present(cx, ("search-recent", 0usize)),
        "what cannot be read counts as nothing"
    );
    assert!(present(cx, ("search-browse", 0usize)));
}

#[gpui_kit::test]
fn filters_narrow_the_results(cx: &mut TestAppContext) {
    /// The song, the album and the result of the source.
    fn shown(cx: &mut VisualTestContext) -> [bool; 3] {
        [
            present(cx, ("search-track", 1u64)),
            present(cx, ("search-album", 2u64)),
            present(cx, ("search-live", pack(10, 0))),
        ]
    }

    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![source_status(10, "Remote Box", Capabilities::LIVE_SEARCH, true)],
        ..Default::default()
    });
    for text in ["night", "nights"] {
        answer_search(
            &engine,
            text,
            SearchHits {
                tracks: vec![track(1, "Night Drive")],
                albums: vec![album(2, "Night Album")],
                ..SearchHits::default()
            },
        );
        answer_live(
            &engine,
            SourceId(10),
            text,
            vec![LiveHit {
                video: false,
                track: remote("item-1", "Night Remote", None),
                known: None,
            }],
        );
    }
    let (_, cx) = open(cx, engine.clone(), search_route(Some("night")));
    wait(cx, 310);
    assert_eq!(shown(cx), [true, true, true]);
    assert!(present(cx, ("search-filter", 0usize)));
    assert!(present(cx, ("search-filter", 1usize)));
    assert!(present(cx, ("search-filter", 2usize)));
    for empty in [3usize, 4, 5] {
        assert!(
            !present(cx, ("search-filter", empty)),
            "a part without results has no chip: {empty}"
        );
    }
    let all = t!("find.filter-count", name = "All", count = 3).to_string();
    let songs = t!("find.filter-count", name = "Songs", count = 1).to_string();
    let chips = tree(cx);
    assert_eq!(toggled(&chips, &all).as_deref(), Some("True"));
    assert_eq!(toggled(&chips, &songs).as_deref(), Some("False"));

    click(cx, ("search-filter", 1usize));
    assert_eq!(shown(cx), [true, false, false]);
    assert_eq!(toggled(&tree(cx), &songs).as_deref(), Some("True"));

    click(cx, "search-input");
    key(cx, "end");
    cx.simulate_input("s");
    frame(cx);
    wait(cx, 310);
    assert_eq!(shown(cx), [true, false, false], "a new text keeps the filter");

    click(cx, ("search-filter-source", 10u64));
    assert_eq!(shown(cx), [false, false, true]);

    engine.set_sources(SourcesSlice::default());
    frame(cx);
    assert!(!present(cx, ("search-filter-source", 10u64)));
    assert_eq!(
        shown(cx),
        [true, true, false],
        "without its source the filter goes back to all"
    );
}

#[gpui_kit::test]
fn long_sections_are_cut_and_open_up(cx: &mut TestAppContext) {
    fn songs(cx: &mut VisualTestContext) -> usize {
        (1..=12u64).filter(|id| present(cx, ("search-track", *id))).count()
    }

    let engine = FakeEngine::new();
    answer_search(
        &engine,
        "night",
        SearchHits {
            tracks: (1..=12).map(|id| track(id, &format!("Night {id}"))).collect(),
            albums: vec![album(2, "Night Album")],
            ..SearchHits::default()
        },
    );
    let (_, cx) = open(cx, engine.clone(), search_route(Some("night")));
    cx.simulate_resize(size(px(1280.0), px(1600.0)));
    wait(cx, 41);
    assert_eq!(songs(cx), 5);
    assert!(
        present(cx, ("search-album", 2u64)),
        "the next part is right after the cut one"
    );
    let shown = tree(cx);
    assert!(
        has_text(&shown, "Songs (12)"),
        "the header still says how many there are"
    );
    assert!(named(&shown, "Button", &t!("find.show-all", count = 12)));

    key(cx, "down down down down down down");
    assert_eq!(selected(cx, ("search-show-all", 1usize)), Some(true));
    key(cx, "enter");
    assert_eq!(songs(cx), 12);
    assert!(!present(cx, ("search-show-all", 1usize)));
    assert!(!present(cx, ("search-album", 2u64)), "it chose the songs");

    click(cx, ("search-filter", 0usize));
    assert_eq!(songs(cx), 5);
    click(cx, ("search-show-all", 1usize));
    assert_eq!(songs(cx), 12, "one click is enough");
}

#[gpui_kit::test]
fn nothing_found_says_so_once(cx: &mut TestAppContext) {
    let engine = SlowEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![
            source_status(10, "First Box", Capabilities::LIVE_SEARCH, true),
            source_status(11, "Second Box", Capabilities::LIVE_SEARCH, true),
        ],
        ..Default::default()
    });
    let (_, cx) = open(cx, engine.clone(), search_route(Some("zzz")));
    wait(cx, 310);
    let nothing = t!("find.nothing-title", text = "zzz");
    engine.answer_search("zzz", SearchHits::default());
    engine.answer_live(SourceId(10), "zzz", Ok(Vec::new()));
    frame(cx);
    frame(cx);
    assert!(
        !has_text(&tree(cx), nothing.as_ref()),
        "one source has not answered yet"
    );

    engine.answer_live(
        SourceId(11),
        "zzz",
        Err(CoreError::new(ErrorCode::Offline, "the test is offline")),
    );
    frame(cx);
    frame(cx);
    let shown = tree(cx);
    assert!(has_text(&shown, nothing.as_ref()));
    assert!(!has_text(&shown, t!("find.library-no-matches").as_ref()));
    assert!(!has_text(
        &shown,
        t!("find.source-no-matches", source = "First Box").as_ref()
    ));
    assert!(
        has_text(&shown, t!("find.error-offline").as_ref()),
        "what went wrong is still said"
    );
    assert!(present(cx, "search-add-source"));
}

#[gpui_kit::test]
fn escape_clears_the_text(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    answer_search(
        &engine,
        "night",
        SearchHits {
            tracks: vec![track(1, "Night Drive")],
            ..SearchHits::default()
        },
    );
    let (_, cx) = open(cx, engine.clone(), search_route(Some("night")));
    wait(cx, 41);
    assert!(present(cx, ("search-track", 1u64)));

    // Nobody has clicked into the field: it has the focus from the start.
    key(cx, "escape");
    assert!(!present(cx, ("search-track", 1u64)));
    assert!(!present(cx, ("search-filter", 0usize)));
    assert!(has_text(&tree(cx), t!("find.search-empty-title").as_ref()));

    cx.simulate_input("night");
    frame(cx);
    wait(cx, 41);
    assert!(present(cx, ("search-track", 1u64)), "the field keeps the focus");

    click(cx, ("search-track", 1u64));
    key(cx, "escape");
    assert!(
        present(cx, ("search-track", 1u64)),
        "in the list Escape does not touch the text"
    );
    key(cx, "ctrl-f");
    let asked = engine.asked().len();
    cx.simulate_input("x");
    frame(cx);
    assert!(!present(cx, ("search-track", 1u64)), "the previous query is gone");
    assert_eq!(
        engine.asked().get(asked),
        Some(&Query::Search {
            text: "x".into(),
            limit: SEARCH_LIMIT,
        }),
        "Ctrl+F goes to the field and selects its text"
    );
}

#[gpui_kit::test]
fn the_cover_plays_at_once(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    answer_search(
        &engine,
        "night",
        SearchHits {
            tracks: vec![track(1, "Night Drive")],
            albums: vec![album(2, "Night Album")],
            ..SearchHits::default()
        },
    );
    let (host, cx) = open(cx, engine.clone(), search_route(Some("night")));
    wait(cx, 41);
    cx.update(|window, cx| window.hover(("search-album", 2u64), cx));
    frame(cx);
    click(cx, ("search-play-album", 2u64));
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Album(AlbumId(2)),
            start: Start::First,
            shuffle: None,
        }))
    );
    assert_eq!(
        cx.read(|cx| host.read(cx).ui.nav.current(cx)),
        home(),
        "it plays without opening the album"
    );
}

#[gpui_kit::test]
fn search_start_shows_recent_additions_once(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 50_000,
        ..Default::default()
    });
    let query = Query::Recent {
        what: RecentKind::Added,
        limit: 5,
    };
    engine.answer(
        query.clone(),
        QueryResult::Recent(vec![RecentItem {
            at: 0,
            album: Some(album(7, "New arrival")),
            track: None,
        }]),
    );
    let (_, cx) = open(cx, engine.clone(), search_route(None));
    frame(cx);
    assert!(has_text(&tree(cx), "New arrival"));
    frame(cx);
    assert_eq!(engine.asked().iter().filter(|q| **q == query).count(), 1);
}

#[gpui_kit::test]
fn opening_a_large_folder_reads_just_the_first_page(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let songs = (1..=FOLDER_PAGE).map(|id| track(i64::from(id), "Song")).collect();
    answer_folder(&engine, SourceId(1), "", Vec::new(), songs, 50_000);
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Folders,
            id: Some(1),
            text: None,
        },
    );
    frame(cx);
    assert!(present(cx, ("folder-track", 1u64)));
    assert_eq!(
        engine
            .asked()
            .iter()
            .filter(|q| matches!(q, Query::Folder { .. }))
            .count(),
        1
    );
}
