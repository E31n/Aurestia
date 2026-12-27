//! Mixes, recent and statistics pages, driven with the fake engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    DayTotal, Intent, LibrarySlice, MixCard, MixKind, PlayTarget, Query, QueryResult, QueueIntent, Ranked, RecentItem,
    RecentKind, SourceState, SourceStatus, SourcesSlice, Start, StatsRange, StatsReport,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, ArtistId, CoverId, SourceId, TrackId};
use au_contracts::model::{Album, ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, TestAppContext, VisualTestContext};
use serde_json::Value;

fn at(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn prepare(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, route: Route) -> (UiCx, &mut VisualTestContext) {
    prepare(cx);
    open_ready(cx, engine, route)
}

fn open_ready(cx: &mut TestAppContext, engine: Arc<FakeEngine>, route: Route) -> (UiCx, &mut VisualTestContext) {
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
    frame(vcx);
    (ui, vcx)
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

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn library(revision: u64, tracks: u32) -> LibrarySlice {
    LibrarySlice {
        tracks,
        albums: 1,
        artists: 1,
        total_ms: 1_440_000,
        analysed: 0,
        revision,
    }
}

fn track(id: i64, title: &str) -> Track {
    Track {
        id: TrackId(id),
        title: title.to_owned(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "The Testers".to_owned(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: Some(2024),
        genres: Vec::new(),
        duration_ms: 180_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn album(id: i64, title: &str) -> Album {
    Album {
        id: AlbumId(id),
        title: title.to_owned(),
        artist: Some(ArtistRef {
            id: ArtistId(1),
            name: "The Testers".to_owned(),
        }),
        year: Some(2024),
        cover: None,
        track_count: 1,
        duration_ms: 180_000,
        compilation: false,
        added_at: 0,
    }
}

fn ranked(id: i64, name: &str, plays: u32, listened_ms: u64) -> Ranked {
    Ranked {
        id,
        name: name.to_owned(),
        plays,
        listened_ms,
        cover: None,
    }
}

fn report(plays: u32, listened_ms: u64, streak_days: u32, discovered: u32, name: &str) -> StatsReport {
    StatsReport {
        plays,
        listened_ms,
        streak_days,
        discovered,
        top_tracks: vec![ranked(1, &format!("{name} Song"), plays, listened_ms)],
        top_artists: vec![ranked(1, &format!("{name} Artist"), plays, listened_ms)],
        top_albums: vec![ranked(1, &format!("{name} Album"), plays, listened_ms)],
        by_day: Vec::new(),
        by_hour: vec![0; 24],
    }
}

fn answer_stats(engine: &FakeEngine, range: StatsRange, report: StatsReport) {
    engine.answer(Query::Stats { range }, QueryResult::Stats(report));
}

fn answer_recent(engine: &FakeEngine, what: RecentKind, items: Vec<RecentItem>) {
    engine.answer(Query::Recent { what, limit: 24 }, QueryResult::Recent(items));
}

#[gpui_kit::test]
fn mix_cards_say_why(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    let song_radio = MixKind::SongRadio { seed: TrackId(1) };
    engine.answer(
        Query::Mixes,
        QueryResult::Mixes(vec![
            MixCard {
                kind: song_radio,
                because: Some("Alpha".to_owned()),
                covers: vec![CoverId(1), CoverId(2), CoverId(3), CoverId(4)],
                count: 12,
            },
            MixCard {
                kind: MixKind::MostPlayed,
                because: None,
                covers: Vec::new(),
                count: 8,
            },
        ]),
    );
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Mixes));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(
        &shown,
        t!("discover.because-you-like", name = "Alpha".to_owned()).as_ref()
    ));
    assert!(contains_text(&shown, t!("discover.mix-song-radio").as_ref()));
    assert!(contains_text(&shown, t!("discover.mix-most-played").as_ref()));
    assert!(contains_text(&shown, t!("discover.mix-most-played-why").as_ref()));
    assert!(contains_text(&shown, t!("kit.songs", count = 12).as_ref()));
    assert!(contains_text(&shown, t!("discover.tab-mixes").as_ref()));
    assert!(contains_text(&shown, t!("discover.tab-recent").as_ref()));
    assert!(contains_text(&shown, t!("discover.tab-stats").as_ref()));

    click(cx, ("mix-card", 0usize));
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Mix(song_radio),
            start: Start::First,
            shuffle: None,
        })),
        "one press on a card plays its mix"
    );

    let before = engine.intents().len();
    click(cx, ("mix-play-button", 1usize));
    assert_eq!(engine.intents().len(), before + 1, "the play button plays once");
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Mix(MixKind::MostPlayed),
            start: Start::First,
            shuffle: None,
        }))
    );

    click(cx, "discover-tab-recent-button");
    assert_eq!(cx.update(|_, cx| ui.nav.current(cx)).kind, RouteKind::Recent);

    engine.refuse(Query::Mixes, CoreError::new(ErrorCode::Unsupported, "offline"));
    engine.set_library(library(2, 8));
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(
        contains_text(&shown, "Because you like Alpha"),
        "old cards stay while a reload fails"
    );
    assert!(contains_text(&shown, t!("discover.mix-most-played").as_ref()));
}

#[test]
fn statistics_layout() {
    for (name, size) in [
        ("library/statistics", DESKTOP),
        (
            "library/statistics-narrow",
            gpui_kit::size(gpui_kit::px(390.), gpui_kit::px(820.)),
        ),
    ] {
        au_ui_kit::testing::shot(name, size, ThemeMode::Dark, |window, cx| {
            let engine = FakeEngine::new();
            engine.set_library(library(1, 8));
            let mut stats = report(127, 22_500_000, 5, 18, "Morning");
            stats.top_tracks = vec![
                ranked(1, "Lanterns", 16, 3_000_000),
                ranked(2, "The Quiet Hours", 12, 2_200_000),
                ranked(3, "After Midnight", 8, 1_600_000),
            ];
            stats.top_artists = vec![
                ranked(1, "The Midnight Ensemble", 24, 4_000_000),
                ranked(2, "Harbor Trio", 19, 3_600_000),
            ];
            stats.top_albums = vec![
                ranked(1, "Nocturne in Amber", 20, 3_600_000),
                ranked(2, "Quiet Signals", 14, 2_800_000),
            ];
            stats.by_day = [1_800_000, 3_600_000, 7_500_000, 4_300_000, 5_300_000]
                .into_iter()
                .enumerate()
                .map(|(i, listened_ms)| DayTotal {
                    day: 20261221 + i as i32,
                    listened_ms,
                })
                .collect();
            stats.by_hour[8] = 1_800_000;
            stats.by_hour[10] = 900_000;
            stats.by_hour[14] = 3_600_000;
            stats.by_hour[17] = 2_500_000;
            stats.by_hour[18] = 7_500_000;
            stats.by_hour[19] = 6_200_000;
            answer_stats(&engine, StatsRange::Week, stats);
            let route = at(RouteKind::Stats);
            let ui = UiCx {
                engine,
                nav: Nav::new(route.clone(), cx),
            };
            ui.share(cx);
            let mut registry = Registry::default();
            au_ui_library::register(&mut registry);
            registry.install(cx);
            Registry::open(route, &ui, window, cx)
        });
    }
}

#[gpui_kit::test]
fn hourly_history_without_dates_does_not_show_an_empty_state(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    let mut stats = report(2, 240_000, 0, 1, "Morning");
    stats.by_hour[9] = 240_000;
    answer_stats(&engine, StatsRange::Week, stats);
    let (_, cx) = open(cx, engine, at(RouteKind::Stats));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(
        &shown,
        t!("discover.heatmap-hour-summary", peak_hour = "09:00".to_owned()).as_ref()
    ));
    assert!(!contains_text(&shown, t!("discover.heatmap-empty").as_ref()));
}

#[gpui_kit::test]
fn stats_ranges(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    answer_stats(&engine, StatsRange::Week, report(1111, 2_700_000, 2, 31, "Week"));
    answer_stats(&engine, StatsRange::Month, report(2222, 9_000_000, 5, 62, "Month"));
    answer_stats(&engine, StatsRange::Year, report(3333, 10_800_000, 10, 93, "Year"));
    answer_stats(&engine, StatsRange::All, report(4444, 720_000, 30, 124, "All"));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Stats));
    frame(cx);

    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("discover.stats-local-note").as_ref()));
    assert!(contains_text(&shown, "Week Song"));
    assert!(contains_text(&shown, "Week Artist"));
    assert!(contains_text(&shown, "Week Album"));
    assert!(contains_text(
        &shown,
        t!("discover.time-minutes", minutes = 45).as_ref()
    ));
    assert!(contains_text(&shown, t!("discover.streak-days", count = 2).as_ref()));
    assert!(contains_text(&shown, "1111"));
    assert!(contains_text(&shown, "31"));

    for (id, range, name, values) in [
        ("stats-range-month", StatsRange::Month, "Month", ["2222", "62"]),
        ("stats-range-year", StatsRange::Year, "Year", ["3333", "93"]),
        ("stats-range-all", StatsRange::All, "All", ["4444", "124"]),
    ] {
        click(cx, id);
        frame(cx);
        frame(cx);
        assert!(
            engine.asked().contains(&Query::Stats { range }),
            "the {range:?} range is asked"
        );
        let shown = tree_nodes(cx);
        assert!(contains_text(&shown, &format!("{name} Song")), "{name} song");
        assert!(contains_text(&shown, &format!("{name} Artist")), "{name} artist");
        assert!(contains_text(&shown, &format!("{name} Album")), "{name} album");
        for value in values {
            assert!(contains_text(&shown, value), "{name} shows {value}");
        }
        assert!(!contains_text(&shown, "Week Song"), "old range is replaced");
    }

    let shown = tree_nodes(cx);
    assert!(contains_text(
        &shown,
        t!("discover.time-minutes", minutes = 12).as_ref()
    ));
    assert!(contains_text(&shown, t!("discover.streak-days", count = 30).as_ref()));

    engine.answer(
        Query::Stats { range: StatsRange::All },
        QueryResult::Stats(StatsReport::default()),
    );
    engine.set_library(library(2, 8));
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("discover.stats-empty-title").as_ref()));
    assert!(contains_text(&shown, t!("discover.stats-empty-help").as_ref()));
}

#[gpui_kit::test]
fn heat_map_by_day_and_hour(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    let mut sample = report(3, 12_600_000, 2, 1, "Heat");
    sample.by_day = vec![
        DayTotal {
            day: 20261221,
            listened_ms: 3_600_000,
        },
        DayTotal {
            day: 20261222,
            listened_ms: 7_200_000,
        },
        DayTotal {
            day: 20261224,
            listened_ms: 1_800_000,
        },
    ];
    let mut hours = vec![0u64; 24];
    hours[9] = 5_400_000;
    hours[20] = 7_200_000;
    sample.by_hour = hours;
    answer_stats(&engine, StatsRange::Week, sample);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Stats));
    frame(cx);

    let shown = tree_nodes(cx);
    let summary = t!(
        "discover.heatmap-summary",
        days = 3usize,
        peak_day = "2026-12-22".to_owned(),
        peak_hour = "20:00".to_owned()
    )
    .to_string();
    assert!(contains_text(&shown, &summary), "text alternative: {summary}");
    let day_cell = t!(
        "discover.heatmap-day-cell",
        day = "2026-12-22".to_owned(),
        time = "2h 0m".to_owned()
    )
    .to_string();
    assert!(contains_text(&shown, &day_cell), "day cell: {day_cell}");
    let hour_cell = t!(
        "discover.heatmap-hour-cell",
        hour = "20".to_owned(),
        time = "2h 0m".to_owned()
    )
    .to_string();
    assert!(contains_text(&shown, &hour_cell), "hour cell: {hour_cell}");
    assert!(contains_text(&shown, t!("discover.heatmap-title").as_ref()));
    assert!(contains_text(&shown, t!("discover.heatmap-by-day").as_ref()));
    assert!(contains_text(&shown, t!("discover.heatmap-by-hour").as_ref()));
    assert!(contains_text(&shown, "Mon"));
    assert!(contains_text(&shown, "Sun"));
}

#[gpui_kit::test]
fn share_picture_contains_no_server_names(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    engine.set_sources(SourcesSlice {
        sources: vec![SourceStatus {
            config: SourceConfig {
                id: SourceId(1),
                kind: SourceKind::Subsonic,
                name: "Secret Basement NAS".to_owned(),
                enabled: true,
                priority: 0,
                base_url: Some("https://private.example.test".to_owned()),
                username: Some("owner".to_owned()),
                options: Value::Null,
            },
            state: SourceState::Idle,
            tracks: 8,
            last_sync_at: None,
            capabilities: Capabilities::empty(),
        }],
        ..Default::default()
    });
    answer_stats(&engine, StatsRange::Week, report(1111, 2_700_000, 2, 31, "Share"));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Stats));
    frame(cx);

    click(cx, "stats-share-button");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("discover.share-title").as_ref()));
    assert!(contains_text(&shown, t!("discover.share-footer").as_ref()));
    assert!(contains_text(&shown, "Share Song"));
    assert!(contains_text(&shown, "Share Artist"));
    assert!(!contains_text(&shown, "Secret Basement NAS"));
    assert!(!contains_text(&shown, "private.example.test"));

    click(cx, "stats-share-close");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(!contains_text(&shown, t!("discover.share-title").as_ref()));
}

#[gpui_kit::test]
fn recent_has_three_parts(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    answer_recent(
        &engine,
        RecentKind::Added,
        vec![RecentItem {
            at: 0,
            album: Some(album(5, "First Light")),
            track: None,
        }],
    );
    answer_recent(
        &engine,
        RecentKind::Played,
        vec![RecentItem {
            at: 0,
            album: None,
            track: Some(track(1, "Alpha")),
        }],
    );
    answer_recent(
        &engine,
        RecentKind::OnThisDay,
        vec![RecentItem {
            at: 0,
            album: None,
            track: Some(track(2, "Bravo")),
        }],
    );
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Recent));
    frame(cx);
    let shown = tree_nodes(cx);
    for key in [
        "discover.recent-added",
        "discover.recent-played",
        "discover.recent-on-this-day",
    ] {
        assert!(contains_text(&shown, t!(key).as_ref()), "missing {key}");
    }
    assert!(contains_text(&shown, "First Light"));
    assert!(contains_text(&shown, "Alpha"));
    assert!(contains_text(&shown, "Bravo"));
    assert!(contains_text(&shown, "1970-01-01"));

    click(cx, ("recent-item-played", 0usize));
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(1)]),
            start: Start::First,
            shuffle: None,
        }))
    );

    let before = engine.intents().len();
    click(cx, ("recent-item-added", 0usize));
    assert_eq!(
        cx.update(|_, cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(5),
            text: None,
        }
    );
    assert_eq!(
        engine.intents().len(),
        before,
        "opening an album sends one press to the page"
    );

    click(cx, "discover-tab-stats-button");
    assert_eq!(cx.update(|_, cx| ui.nav.current(cx)).kind, RouteKind::Stats);

    let offline = CoreError::new(ErrorCode::Unsupported, "offline");
    for what in [RecentKind::Added, RecentKind::Played, RecentKind::OnThisDay] {
        engine.refuse(Query::Recent { what, limit: 24 }, offline.clone());
    }
    engine.set_library(library(2, 8));
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "First Light"), "old recent items stay on failure");
    assert!(contains_text(&shown, "Alpha"));

    answer_recent(&engine, RecentKind::Added, Vec::new());
    answer_recent(&engine, RecentKind::Played, Vec::new());
    answer_recent(&engine, RecentKind::OnThisDay, Vec::new());
    engine.set_library(library(3, 8));
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("discover.recent-empty-title").as_ref()));
    assert!(contains_text(&shown, t!("discover.recent-empty-help").as_ref()));
}

#[gpui_kit::test]
fn empty_states(cx: &mut TestAppContext) {
    prepare(cx);

    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    engine.answer(Query::Mixes, QueryResult::Mixes(Vec::new()));
    {
        let (_, view) = open_ready(cx, engine.clone(), at(RouteKind::Mixes));
        frame(view);
        let shown = tree_nodes(view);
        assert!(contains_text(&shown, t!("discover.mixes-empty-title").as_ref()));
        assert!(contains_text(&shown, t!("discover.mixes-empty-help").as_ref()));
        assert!(contains_text(&shown, t!("discover.mixes-title").as_ref()));
    }

    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    for what in [RecentKind::Added, RecentKind::Played, RecentKind::OnThisDay] {
        answer_recent(&engine, what, Vec::new());
    }
    {
        let (_, view) = open_ready(cx, engine.clone(), at(RouteKind::Recent));
        frame(view);
        let shown = tree_nodes(view);
        assert!(contains_text(&shown, t!("discover.recent-empty-title").as_ref()));
        assert!(contains_text(&shown, t!("discover.recent-empty-help").as_ref()));
    }

    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    answer_stats(&engine, StatsRange::Week, StatsReport::default());
    {
        let (_, view) = open_ready(cx, engine.clone(), at(RouteKind::Stats));
        frame(view);
        let shown = tree_nodes(view);
        assert!(contains_text(&shown, t!("discover.stats-empty-title").as_ref()));
        assert!(contains_text(&shown, t!("discover.stats-empty-help").as_ref()));
    }
}

#[gpui_kit::test]
fn mixes_show_recent_music_and_this_weeks_artists(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1, 8));
    engine.answer(
        Query::Mixes,
        QueryResult::Mixes(vec![MixCard {
            kind: MixKind::MostPlayed,
            because: None,
            covers: Vec::new(),
            count: 8,
        }]),
    );
    engine.answer(
        Query::Recent {
            what: RecentKind::Played,
            limit: 5,
        },
        QueryResult::Recent(vec![RecentItem {
            at: 0,
            track: Some(track(1, "Last Song")),
            album: None,
        }]),
    );
    answer_stats(&engine, StatsRange::Week, report(1, 90_000, 1, 1, "Weekly"));
    let (_, cx) = open(cx, engine, at(RouteKind::Mixes));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Last Song"));
    assert!(contains_text(&shown, "Weekly Artist"));
}

#[gpui_kit::test]
fn failed_range_never_shows_the_previous_totals(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    answer_stats(&engine, StatsRange::Week, report(1, 90_000, 1, 1, "Weekly"));
    engine.refuse(
        Query::Stats {
            range: StatsRange::Month,
        },
        CoreError::new(ErrorCode::Unsupported, "offline"),
    );
    let (_, cx) = open(cx, engine, at(RouteKind::Stats));
    click(cx, "stats-range-month");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(!contains_text(&shown, "Weekly Artist"));
    assert!(contains_text(&shown, t!("discover.load-failed").as_ref()));
}
