#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    ArtistPage, Intent, LibrarySlice, PlayTarget, Query, QueryResult, QueueIntent, Start, TrackFilter, TrackPage,
    TrackSort, TrackSortKey,
};
use au_contracts::ids::{ArtistId, TrackId};
use au_contracts::model::{Artist, ArtistRef, Track};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> (UiCx, &mut VisualTestContext) {
    let route = Route {
        kind: RouteKind::Artists,
        id: None,
        text: None,
    };
    let ui = cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
        let ui = UiCx {
            engine,
            nav: Nav::new(route.clone(), cx),
        };
        ui.share(cx);
        let mut registry = Registry::default();
        au_ui_library::register(&mut registry);
        registry.install(cx);
        ui
    });
    let open_ui = ui.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = Registry::open(route, &open_ui, window, cx);
        Root::new(view, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    frame(cx);
    (ui, cx)
}

fn choose(cx: &mut VisualTestContext, trigger: &'static str, index: usize) {
    cx.update(|window, cx| window.click(trigger, cx));
    frame(cx);
    cx.update(|window, cx| window.within("popup-menu").click(index, cx));
    frame(cx);
    frame(cx);
}

fn artist(id: i64, name: &str, albums: u32, songs: u32) -> Artist {
    Artist {
        id: ArtistId(id),
        name: name.into(),
        album_count: albums,
        track_count: songs,
        cover: None,
    }
}

fn answer(engine: &FakeEngine, offset: u32, limit: u32, items: Vec<Artist>, total: u32) {
    engine.answer(
        Query::Artists { offset, limit },
        QueryResult::Artists(ArtistPage { items, total, offset }),
    );
}

fn library(engine: &FakeEngine, artists: u32, revision: u64) {
    engine.set_library(LibrarySlice {
        tracks: 1000,
        artists,
        revision,
        ..Default::default()
    });
}

fn answer_songs(engine: &FakeEngine, id: i64) {
    let track = Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: vec![ArtistRef {
            id: ArtistId(id),
            name: format!("Artist {id}"),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 120_000,
        cover: None,
        versions: Vec::new(),
        state: Default::default(),
        trim: Default::default(),
        bpm: None,
        key: None,
    };
    engine.answer(
        Query::Tracks {
            filter: TrackFilter::Artist(ArtistId(id)),
            sort: TrackSort {
                by: TrackSortKey::Album,
                descending: false,
            },
            offset: 0,
            limit: 200,
        },
        QueryResult::Tracks(TrackPage {
            items: vec![track],
            total: 1,
            offset: 0,
        }),
    );
}

fn assert_first(ui: &UiCx, cx: &mut VisualTestContext, id: i64) {
    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert_eq!(
        cx.read(|cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Artist,
            id: Some(id),
            text: None
        }
    );
}

#[gpui_kit::test]
fn search_and_filter_use_the_full_index_once_per_revision(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    library(&engine, 501, 1);
    let first: Vec<_> = (1..=500).map(|i| artist(i, &format!("Artist {i:03}"), 0, 1)).collect();
    answer(&engine, 0, 200, first[..200].to_vec(), 501);
    answer(&engine, 0, 500, first, 501);
    answer(&engine, 500, 500, vec![artist(501, "Zénith", 3, 42)], 501);
    let (ui, cx) = open(cx, engine.clone());
    assert!(
        !engine
            .asked()
            .iter()
            .any(|q| matches!(q, Query::Artists { limit: 500, .. }))
    );
    choose(cx, "artists-sort", 1);
    cx.update(|w, c| w.click("artists-search", c));
    cx.simulate_input(" z");
    frame(cx);
    cx.simulate_input("ÉN ");
    frame(cx);
    frame(cx);
    assert!(cx.update(|w, _| w.try_find(("grid-caption", 0usize)).is_some()));
    assert!(cx.update(|w, _| w.try_find(("grid-caption", 1usize)).is_none()));
    choose(cx, "artists-filter", 2);
    cx.update(|w, c| w.click("artists-show-all", c));
    frame(cx);
    frame(cx);
    assert!(cx.update(|w, _| w.try_find(("grid-caption", 1usize)).is_some()));
    assert_eq!(
        engine
            .asked()
            .iter()
            .filter(|q| matches!(q, Query::Artists { limit: 500, .. }))
            .count(),
        2
    );
    assert!(
        !engine
            .asked()
            .iter()
            .any(|q| matches!(q, Query::Artist { .. } | Query::Tracks { .. }))
    );
    assert_first(&ui, cx, 501);
}

#[gpui_kit::test]
fn reversed_album_sort_and_batch_selection_share_the_filtered_order(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    library(&engine, 3, 1);
    let artists = vec![artist(1, "A", 0, 1), artist(2, "B", 4, 20), artist(3, "C", 2, 10)];
    answer(&engine, 0, 200, artists.clone(), 3);
    answer(&engine, 0, 500, artists, 3);
    answer_songs(&engine, 2);
    answer_songs(&engine, 3);
    let (ui, cx) = open(cx, engine.clone());
    choose(cx, "artists-filter", 1);
    choose(cx, "artists-sort", 2);
    choose(cx, "artists-sort", 4);
    cx.update(|w, c| w.click(("grid-tile", 0usize), c));
    frame(cx);
    cx.update(|w, c| w.click(("grid-check", 1usize), c));
    frame(cx);
    cx.simulate_keystrokes("enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(3), TrackId(2)]),
            start: Start::First,
            shuffle: None,
        }))
    );
    // The first title click narrows the batch without navigating, even in a sorted grid.
    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)).kind, RouteKind::Artists);
    assert_eq!(cx.update(|w, _| w.find(("grid-tile", 1usize)).selected()), Some(false));
    assert_first(&ui, cx, 3);
}

#[gpui_kit::test]
fn partial_snapshot_can_retry_and_refresh_with_the_library(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    library(&engine, 2, 1);
    let first = artist(1, "A", 0, 3);
    answer(&engine, 0, 200, vec![first.clone(), artist(2, "B", 0, 4)], 2);
    answer(&engine, 0, 500, vec![first.clone()], 2);
    let (ui, cx) = open(cx, engine.clone());
    choose(cx, "artists-filter", 1);
    answer(&engine, 1, 500, vec![artist(2, "B", 0, 4)], 2);
    cx.update(|w, c| w.click("artists-retry", c));
    frame(cx);
    frame(cx);
    assert!(cx.update(|w, _| w.try_find("artists-show-all").is_some()));
    answer(&engine, 0, 500, vec![first, artist(3, "C", 1, 10)], 2);
    library(&engine, 2, 2);
    frame(cx);
    frame(cx);
    assert_first(&ui, cx, 3);
}
