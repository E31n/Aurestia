#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    AlbumFilter, AlbumPage, AlbumSort, AlbumSortKey, ArtistDetail, Intent, LibrarySlice, PlayTarget, Query,
    QueryResult, QueueIntent, Start, TrackFilter, TrackPage, TrackSort,
};
use au_contracts::ids::{AlbumId, ArtistId, TrackId};
use au_contracts::model::{Album, Artist, ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Size, TestAppContext, VisualTestContext, px};

const ARTIST: ArtistId = ArtistId(7);

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, route: Route) -> (UiCx, &mut VisualTestContext) {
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

fn track(id: i64) -> Track {
    Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: vec![ArtistRef {
            id: ARTIST,
            name: "Lin".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 120_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn detail() -> ArtistDetail {
    ArtistDetail {
        artist: Artist {
            id: ARTIST,
            name: "Lin".into(),
            track_count: 11,
            album_count: 1,
            cover: None,
        },
        albums: Vec::new(),
        appears_on: vec![Album {
            id: AlbumId(9),
            title: "Guest appearance".into(),
            artist: Some(ArtistRef {
                id: ArtistId(8),
                name: "Luca".into(),
            }),
            year: Some(2024),
            cover: None,
            track_count: 1,
            duration_ms: 120_000,
            compilation: false,
            added_at: 0,
        }],
        top: (1..=10).map(track).collect(),
    }
}

fn artist_page(
    cx: &mut TestAppContext,
    engine: Arc<FakeEngine>,
    detail: ArtistDetail,
) -> (UiCx, &mut VisualTestContext) {
    engine.set_library(LibrarySlice {
        tracks: 11,
        artists: 2,
        albums: 1,
        ..LibrarySlice::default()
    });
    engine.answer(Query::Artist { id: ARTIST }, QueryResult::Artist(detail));
    open(
        cx,
        engine,
        Route {
            kind: RouteKind::Artist,
            id: Some(ARTIST.0),
            text: None,
        },
    )
}

#[gpui_kit::test]
fn all_songs_plays_outside_the_top_ten_and_returns_to_overview(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let filter = TrackFilter::Artist(ARTIST);
    let sort = TrackSort::default();
    let query = Query::Tracks {
        filter: filter.clone(),
        sort,
        offset: 0,
        limit: 200,
    };
    engine.answer(
        query.clone(),
        QueryResult::Tracks(TrackPage {
            items: [1, 10, 11, 2, 3, 4, 5, 6, 7, 8, 9].into_iter().map(track).collect(),
            total: 11,
            offset: 0,
        }),
    );
    let (_, cx) = artist_page(cx, engine.clone(), detail());
    assert!(!engine.asked().contains(&query));
    cx.update(|w, c| w.click("artist-all-songs", c));
    frame(cx);
    assert!(engine.asked().contains(&query));
    let before_click = engine.intents();
    cx.update(|w, c| w.click(("track-row", 2usize), c));
    frame(cx);
    assert_eq!(engine.intents(), before_click);
    cx.update(|w, c| w.double_click(("track-row", 2usize), c));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::List { filter, sort },
            start: Start::Song { id: TrackId(11) },
            shuffle: None
        }))
    );

    cx.update(|w, c| w.click("artist-song-filter", c));
    cx.simulate_input("Night");
    frame(cx);
    assert!(engine.asked().contains(&Query::Tracks {
        filter: TrackFilter::ArtistSearch {
            artist: ARTIST,
            text: "night".into()
        },
        sort,
        offset: 0,
        limit: 200,
    }));
    cx.update(|w, c| w.click("artist-overview", c));
    frame(cx);
    let before_click = engine.intents();
    cx.update(|w, c| w.click(("artist-track-1", 0usize), c));
    frame(cx);
    assert_eq!(engine.intents(), before_click);
    cx.update(|w, c| w.double_click(("artist-track-1", 0usize), c));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Artist(ARTIST),
            start: Start::Song { id: TrackId(1) },
            shuffle: None
        }))
    );
}

#[gpui_kit::test]
fn release_play_does_not_open_the_album(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let (ui, cx) = artist_page(cx, engine.clone(), detail());
    cx.update(|w, c| w.click(("artist-release-play", 9usize), c));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Album(AlbumId(9)),
            start: Start::First,
            shuffle: None,
        }))
    );
    assert_eq!(cx.read(|cx| ui.nav.current(cx)).kind, RouteKind::Artist);
    cx.update(|w, c| w.click(("artist-appears-9", 0usize), c));
    frame(cx);
    assert_eq!(
        cx.read(|cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(9),
            text: None
        }
    );
}

#[gpui_kit::test]
fn guest_credits_open_from_the_artist_filtered_album_grid(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let detail = detail();
    engine.answer(
        Query::Albums {
            filter: AlbumFilter::Artist(ARTIST),
            sort: AlbumSort {
                by: AlbumSortKey::Year,
                descending: false,
            },
            offset: 0,
            limit: 200,
        },
        QueryResult::Albums(AlbumPage {
            items: detail.appears_on.clone(),
            total: 1,
            offset: 0,
        }),
    );
    let (ui, cx) = artist_page(cx, engine, detail);
    cx.simulate_resize(Size {
        width: px(360.),
        height: px(800.),
    });
    frame(cx);
    cx.update(|w, c| w.click("artist-all-albums", c));
    frame(cx);
    frame(cx);
    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert_eq!(
        cx.read(|cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(9),
            text: None
        }
    );
}

#[gpui_kit::test]
fn no_artist_credits_is_distinct_from_an_empty_library(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 2,
        ..LibrarySlice::default()
    });
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Artists,
            id: None,
            text: None,
        },
    );
    assert!(cx.update(|w, _| w.try_find("artists-no-credits").is_some()));
    assert!(!engine.asked().iter().any(|q| matches!(q, Query::Artists { .. })));
}
