//! Downloads and the version picker, driven with the fake engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::{
    DownloadIntent, DownloadItem, DownloadState, DownloadsSlice, Intent, LibraryIntent, PlayTarget, PlaybackIntent,
    PlaybackSlice, Quality, Query, SettingKey, SettingsIntent, SettingsSlice, SourceState, SourceStatus, SourcesSlice,
    SystemSlice,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::platform::Network;
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::controls::{button, sheet};
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, Tokens, UiCx, set_theme, t};
use au_ui_library::versions::version_sheet;
use gpui_kit::component::{Root, v_flex};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, ElementId, FontWeight, IntoElement, ParentElement as _, Render, Size,
    Styled, TestAppContext, VisualTestContext, Window, div, px, text,
};
use serde_json::Value;

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

fn at(kind: RouteKind, id: Option<i64>) -> Route {
    Route { kind, id, text: None }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, route: Route) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let mut registry = Registry::default();
    au_ui_library::register(&mut registry);
    cx.update(|cx| registry.install(cx));
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let view = Registry::open(route, &open_ui, window, cx);
        Root::new(view, window, cx)
    });
    vcx.simulate_resize(DESKTOP);
    frame(vcx);
    (ui, vcx)
}

fn screenshot(window: &mut Window, cx: &mut App, engine: Arc<FakeEngine>, route: Route) -> AnyView {
    let ui = UiCx {
        engine,
        nav: Nav::new(route.clone(), cx),
    };
    ui.share(cx);
    let mut registry = Registry::default();
    au_ui_library::register(&mut registry);
    registry.install(cx);
    Registry::open(route, &ui, window, cx)
}

struct VersionHost {
    track: Track,
}

impl Render for VersionHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let track = self.track.clone();
        div()
            .size_full()
            .child(
                button("open-versions", t!("downloads.version-title")).on_click(move |_, window, cx| {
                    let track = track.clone();
                    sheet(t!("downloads.version-title"), window, cx, move |sheet, _, _| {
                        sheet.child(version_sheet(track.clone()))
                    });
                }),
            )
    }
}

fn open_versions(cx: &mut TestAppContext, engine: Arc<FakeEngine>, track: Track) -> &mut VisualTestContext {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(at(RouteKind::Tracks, None), cx),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_library::register(&mut registry);
        registry.install(cx);
        let host = cx.new(|_| VersionHost { track });
        Root::new(host, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    cx.update(|window, cx| window.click("open-versions", cx));
    frame(cx);
    frame(cx);
    cx
}

fn tree_nodes(cx: &mut VisualTestContext) -> Vec<Value> {
    cx.simulate_accessibility_activation();
    frame(cx);
    let json = cx
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("accessibility gives a tree");
    let tree: Value = serde_json::from_str(&json).expect("the tree is JSON");
    tree["nodes"]
        .as_object()
        .expect("it has nodes")
        .values()
        .cloned()
        .collect()
}

fn contains_text(nodes: &[Value], expected: &str) -> bool {
    nodes.iter().any(|node| {
        node["aria"]["value"]
            .as_str()
            .is_some_and(|value| value.contains(expected))
            || node["aria"]["label"]
                .as_str()
                .is_some_and(|value| value.contains(expected))
    })
}

fn named(nodes: &[Value], role: &str, name: &str) -> bool {
    nodes
        .iter()
        .any(|node| node["aria"]["role"].as_str() == Some(role) && node["aria"]["label"].as_str() == Some(name))
}

fn selected(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<bool> {
    cx.update(|window, _| window.try_find(id).and_then(|row| row.selected()))
}

fn version_pick(version: i64) -> (&'static str, u64) {
    ("version-pick", version as u64)
}

fn version_split(version: i64) -> (&'static str, u64) {
    ("version-split", version as u64)
}

fn click_action(cx: &mut VisualTestContext, version: i64) {
    cx.update(|window, cx| window.click(("download-action", version as u64), cx));
    frame(cx);
}

fn item(
    track: i64,
    version: i64,
    title: &str,
    state: DownloadState,
    done: u64,
    total: Option<u64>,
    error: Option<CoreError>,
) -> DownloadItem {
    DownloadItem {
        track: TrackId(track),
        version: VersionId(version),
        title: title.to_owned(),
        state,
        bytes_done: done,
        bytes_total: total,
        error,
    }
}

fn sample_items() -> Vec<DownloadItem> {
    vec![
        item(
            1,
            11,
            "Slow Motion",
            DownloadState::Running,
            5 * MIB,
            Some(40 * MIB),
            None,
        ),
        item(2, 12, "First Light", DownloadState::Queued, 0, Some(20 * MIB), None),
        item(3, 13, "Afterglow", DownloadState::Done, 8 * MIB, Some(8 * MIB), None),
        item(
            4,
            14,
            "Last Train",
            DownloadState::Failed,
            2 * MIB,
            Some(20 * MIB),
            Some(CoreError::new(ErrorCode::Offline, "offline")),
        ),
        item(
            5,
            15,
            "Amber Rooms",
            DownloadState::Paused,
            MIB,
            Some(9 * MIB),
            Some(CoreError::new(ErrorCode::StorageFull, "full")),
        ),
    ]
}

fn sample_slice(free: Option<u64>) -> DownloadsSlice {
    DownloadsSlice {
        items: sample_items(),
        used_bytes: 800 * MIB,
        cache_bytes: 256 * MIB,
        cache_limit: 2 * GIB,
        free_bytes: free,
        paused: false,
    }
}

fn source_status(id: i64, name: &str) -> SourceStatus {
    SourceStatus {
        config: SourceConfig {
            id: SourceId(id),
            kind: SourceKind::Local,
            name: name.to_owned(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: Value::Null,
        },
        state: SourceState::Idle,
        tracks: 0,
        last_sync_at: None,
        capabilities: Capabilities::empty(),
    }
}

fn sources() -> Vec<SourceStatus> {
    vec![source_status(1, "This computer"), source_status(2, "Home server")]
}

fn sample_track() -> Track {
    let name = "The Midnight Ensemble";
    Track {
        id: TrackId(7),
        title: "Slow Motion".to_owned(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: name.to_owned(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: Some(2024),
        genres: Vec::new(),
        duration_ms: 200_000,
        cover: None,
        versions: vec![
            TrackVersion {
                id: VersionId(21),
                source: SourceId(1),
                item: "music/slow-motion.flac".to_owned(),
                title: "Slow Motion".to_owned(),
                album: None,
                format: AudioFormat {
                    codec: Codec::Flac,
                    sample_rate_hz: Some(96_000),
                    bit_depth: Some(24),
                    channels: Some(2),
                    bitrate_kbps: Some(2914),
                },
                size_bytes: Some(120 * MIB),
                availability: Availability::Local,
                gain: ReplayGain::default(),
            },
            TrackVersion {
                id: VersionId(22),
                source: SourceId(2),
                item: "slow-motion.opus".to_owned(),
                title: "Slow Motion".to_owned(),
                album: None,
                format: AudioFormat {
                    codec: Codec::Opus,
                    sample_rate_hz: Some(48_000),
                    bit_depth: None,
                    channels: Some(2),
                    bitrate_kbps: Some(192),
                },
                size_bytes: Some(12 * MIB),
                availability: Availability::Online,
                gain: ReplayGain::default(),
            },
        ],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

#[gpui_kit::test]
fn empty_downloads_offer_music_without_a_pause_action(cx: &mut TestAppContext) {
    let (_, cx) = open(cx, FakeEngine::new(), at(RouteKind::Downloads, None));
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("downloads.downloads-label").as_str()));
    assert!(contains_text(&shown, t!("downloads.empty-title").as_str()));
    assert!(named(&shown, "Button", t!("downloads.empty-action").as_str()));
    assert!(!named(&shown, "Button", t!("downloads.pause-all").as_str()));
}

#[gpui_kit::test]
fn cache_can_be_cleared_without_saved_downloads(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut slice = sample_slice(None);
    slice.items = Default::default();
    slice.used_bytes = 0;
    engine.set_downloads(slice);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Downloads, None));
    cx.update(|window, cx| window.click("downloads-clear-cache", cx));
    frame(cx);
    assert!(contains_text(
        &tree_nodes(cx),
        t!("settings.storage.clear-title").as_str()
    ));
    assert!(
        !engine
            .intents()
            .contains(&Intent::Download(DownloadIntent::ClearPlaybackCache))
    );
}

#[gpui_kit::test]
fn progress_and_cache_follow_the_latest_downloads(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut slice = sample_slice(None);
    slice.items.truncate(1);
    slice.items[0].bytes_total = Some(0);
    engine.set_downloads(slice.clone());
    engine.set_system(SystemSlice {
        network: Network::Offline,
        ..SystemSlice::default()
    });
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Downloads, None));
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "5 MB"));
    assert!(!contains_text(&shown, "5 MB of 0 B"));

    slice.items[0].bytes_done = 7 * MIB;
    slice.items[0].bytes_total = Some(40 * MIB);
    slice.items[0].state = DownloadState::Queued;
    slice.cache_bytes = 0;
    engine.set_downloads(slice);
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "7 MB of 40 MB"));
    assert!(contains_text(&shown, t!("downloads.reason-offline").as_str()));
    assert!(contains_text(&shown, "0 B of 2 GB"));
    cx.update(|window, cx| window.click("downloads-clear-cache", cx));
    frame(cx);
    assert!(!contains_text(
        &tree_nodes(cx),
        t!("settings.storage.clear-title").as_str()
    ));
}

#[gpui_kit::test]
fn failed_download_can_be_removed_without_retrying(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_downloads(sample_slice(None));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Downloads, None));
    cx.update(|window, cx| window.right_click(("download-row", 14u64), cx));
    frame(cx);
    frame(cx);
    assert!(contains_text(
        &tree_nodes(cx),
        t!("downloads.delete-track", title = "Last Train").as_str()
    ));
    cx.simulate_keystrokes("down");
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::Cancel { version: VersionId(14) }))
    );
}

#[gpui_kit::test]
fn space_adds_up(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_downloads(sample_slice(Some(12 * GIB)));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Downloads, None));
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "800 MB"), "{shown:?}");
    assert!(contains_text(&shown, "256 MB of 2 GB"), "{shown:?}");
    assert!(contains_text(&shown, "12 GB"), "{shown:?}");
    assert!(contains_text(&shown, t!("downloads.downloads-label").as_str()));
    assert!(contains_text(&shown, t!("downloads.cache-label").as_str()));
    assert!(contains_text(&shown, t!("downloads.free-label").as_str()));
    assert!(contains_text(&shown, "Afterglow"));
    assert!(contains_text(&shown, t!("downloads.state-done").as_str()));
    assert!(named(&shown, "Button", t!("downloads.pause-all").as_str()), "{shown:?}");

    cx.update(|window, cx| window.click("downloads-pause-all", cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::PauseAll))
    );

    let mut slice = sample_slice(None);
    slice.paused = true;
    engine.set_downloads(slice);
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "800 MB"), "{shown:?}");
    assert!(contains_text(&shown, "256 MB of 2 GB"), "{shown:?}");
    assert!(
        !contains_text(&shown, t!("downloads.free-label").as_str()),
        "free space is unknown: {shown:?}"
    );
    assert!(
        named(&shown, "Button", t!("downloads.resume-all").as_str()),
        "{shown:?}"
    );
    cx.update(|window, cx| window.click("downloads-pause-all", cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::ResumeAll))
    );
}

#[gpui_kit::test]
fn failed_items_say_why(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut values = BTreeMap::new();
    values.insert(
        SettingKey::DownloadsQuality,
        serde_json::to_value(Quality::Kbps192).expect("quality serializes"),
    );
    engine.set_settings(SettingsSlice {
        values: Arc::new(values),
        logins: Vec::new(),
    });
    engine.set_system(SystemSlice {
        network: Network::Metered,
        ..SystemSlice::default()
    });
    let mut slice = sample_slice(Some(GIB));
    slice.paused = true;
    engine.set_downloads(slice);
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Downloads, None));
    let shown = tree_nodes(cx);
    assert!(
        contains_text(&shown, t!("downloads.error-offline").as_str()),
        "{shown:?}"
    );
    assert!(
        contains_text(&shown, t!("downloads.error-storage-full").as_str()),
        "{shown:?}"
    );
    assert!(
        contains_text(&shown, t!("downloads.reason-metered").as_str()),
        "{shown:?}"
    );
    assert!(
        named(
            &shown,
            "Button",
            t!("downloads.retry-track", title = "Last Train").as_str()
        ),
        "{shown:?}"
    );
    assert!(
        named(
            &shown,
            "Button",
            t!("downloads.stop-track", title = "Slow Motion").as_str()
        ),
        "{shown:?}"
    );
    assert!(
        named(
            &shown,
            "Button",
            t!("downloads.delete-track", title = "Afterglow").as_str()
        ),
        "{shown:?}"
    );
    assert!(
        named(&shown, "Button", t!("downloads.open-settings").as_str()),
        "{shown:?}"
    );
    assert!(
        named(&shown, "Button", t!("downloads.allow-metered").as_str()),
        "{shown:?}"
    );

    // Retry asks again for the song, at the quality chosen in settings.
    click_action(cx, 14);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::Add {
            what: PlayTarget::Tracks(vec![TrackId(4)]),
            quality: Quality::Kbps192,
        }))
    );
    // Stopping and deleting name the version.
    click_action(cx, 11);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::Cancel { version: VersionId(11) }))
    );
    click_action(cx, 13);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::Cancel { version: VersionId(13) }))
    );
    // A full disk opens the storage settings.
    click_action(cx, 15);
    assert_eq!(cx.update(|_, cx| ui.nav.current(cx).kind), RouteKind::Settings);
    // Waiting on a metered network offers to allow it.
    click_action(cx, 12);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Settings(SettingsIntent::Set {
            key: SettingKey::DownloadsMetered,
            value: Value::Bool(true),
        }))
    );
}

#[gpui_kit::test]
fn pick_version(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        sources: sources(),
        ..Default::default()
    });
    let song = sample_track();
    engine.set_playback(PlaybackSlice {
        track: Some(song.clone()),
        version: Some(VersionId(22)),
        ..PlaybackSlice::default()
    });
    let cx = open_versions(cx, engine.clone(), song.clone());
    let shown = tree_nodes(cx);
    assert_eq!(selected(cx, version_pick(22)), Some(true), "{shown:?}");
    assert_eq!(selected(cx, version_pick(21)), Some(false), "{shown:?}");
    assert!(contains_text(&shown, "This computer"), "{shown:?}");
    assert!(contains_text(&shown, "Home server"), "{shown:?}");
    assert!(contains_text(&shown, "FLAC"), "{shown:?}");
    assert!(contains_text(&shown, "24 bit"), "{shown:?}");
    assert!(contains_text(&shown, "96 kHz"), "{shown:?}");
    assert!(contains_text(&shown, "2 914 kbps"), "{shown:?}");
    assert!(contains_text(&shown, "120 MB"), "{shown:?}");
    assert!(contains_text(&shown, "Opus"), "{shown:?}");
    assert!(contains_text(&shown, "192 kbps"), "{shown:?}");
    assert!(contains_text(&shown, "12 MB"), "{shown:?}");
    assert!(
        contains_text(&shown, t!("downloads.version-current").as_str()),
        "{shown:?}"
    );
    assert!(
        named(
            &shown,
            "Button",
            t!(
                "downloads.version-current-version",
                title = "Slow Motion",
                source = "Home server"
            )
            .as_str()
        ),
        "{shown:?}"
    );
    assert!(
        named(
            &shown,
            "Button",
            t!(
                "downloads.version-choose",
                title = "Slow Motion",
                source = "This computer"
            )
            .as_str()
        ),
        "{shown:?}"
    );
    cx.update(|window, cx| window.click(version_pick(21), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playback(PlaybackIntent::SelectVersion {
            track: song.id,
            version: VersionId(21),
        }))
    );
}

#[gpui_kit::test]
fn split_version(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        sources: sources(),
        ..Default::default()
    });
    let song = sample_track();
    let cx = open_versions(cx, engine.clone(), song.clone());
    let shown = tree_nodes(cx);
    assert_eq!(selected(cx, version_pick(21)), Some(true), "{shown:?}");
    assert_eq!(selected(cx, version_pick(22)), Some(false), "{shown:?}");
    assert!(
        named(
            &shown,
            "Button",
            t!(
                "downloads.version-split-version",
                title = "Slow Motion",
                source = "Home server"
            )
            .as_str()
        ),
        "{shown:?}"
    );
    cx.update(|window, cx| window.click(version_split(22), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Library(LibraryIntent::SplitVersion { version: VersionId(22) }))
    );
}

struct SheetHost {
    track: Track,
}

impl Render for SheetHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let heading = t!("downloads.version-title");
        div()
            .size_full()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .p_6()
            .flex()
            .justify_center()
            .child(
                v_flex()
                    .w(px(420.0))
                    .gap_3()
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(tokens.border)
                    .bg(tokens.surface)
                    .p_4()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(heading)),
                    )
                    .child(version_sheet(self.track.clone())),
            )
    }
}

#[test]
fn downloads_page_in_dark() {
    shot("downloads/downloads-dark", DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = FakeEngine::new();
        engine.set_downloads(sample_slice(Some(12 * GIB)));
        screenshot(window, cx, engine, at(RouteKind::Downloads, None))
    });
}

#[test]
fn downloads_page_in_light() {
    shot("downloads/downloads-light", DESKTOP, ThemeMode::Light, |window, cx| {
        let engine = FakeEngine::new();
        engine.set_system(SystemSlice {
            network: Network::Metered,
            ..SystemSlice::default()
        });
        let mut slice = sample_slice(None);
        slice.paused = true;
        engine.set_downloads(slice);
        screenshot(window, cx, engine, at(RouteKind::Downloads, None))
    });
}

#[test]
fn version_sheet_in_dark() {
    shot(
        "downloads/version-sheet-dark",
        Size {
            width: px(480.0),
            height: px(640.0),
        },
        ThemeMode::Dark,
        |_window, cx| {
            let engine = FakeEngine::new();
            let song = sample_track();
            engine.set_sources(SourcesSlice {
                sources: sources(),
                ..Default::default()
            });
            engine.set_playback(PlaybackSlice {
                track: Some(song.clone()),
                version: Some(VersionId(21)),
                ..PlaybackSlice::default()
            });
            let ui = UiCx {
                engine,
                nav: Nav::new(at(RouteKind::Tracks, None), cx),
            };
            ui.share(cx);
            let mut registry = Registry::default();
            au_ui_library::register(&mut registry);
            registry.install(cx);
            cx.new(|_| SheetHost { track: song }).into()
        },
    );
}

#[gpui_kit::test]
fn large_downloads_only_resolve_visible_covers(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut slice = sample_slice(None);
    slice.items = (1..=50_000)
        .map(|id| item(id, id, "Saved", DownloadState::Done, 1, Some(1), None))
        .collect();
    engine.set_downloads(slice);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Downloads, None));
    frame(cx);
    let asked = engine.asked();
    let total: usize = asked
        .iter()
        .filter_map(|query| match query {
            Query::TracksByIds { ids } => Some(ids.len()),
            _ => None,
        })
        .sum();
    assert!((1..256).contains(&total), "requested {total} track records");
}
