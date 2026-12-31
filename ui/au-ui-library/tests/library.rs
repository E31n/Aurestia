#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{
    AlbumDetail, ArtistDetail, Intent, LibrarySlice, PlayTarget, Query, QueryResult, QueueIntent, SettingKey,
    SettingsIntent, SettingsSlice, ShuffleMode, SourceState, SourceStatus, SourcesSlice, Start, TrackFilter, TrackPage,
    TrackSort, TrackSortKey,
};
use au_contracts::ids::{AlbumId, ArtistId, SourceId, TrackId};
use au_contracts::model::{Album, AlbumRef, Artist, ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyView, App, Modifiers, Size, TestAppContext, VisualTestContext, Window, px};
use serde_json::Value;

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

fn key(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frame(cx);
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

fn track(id: i64, title: &str, artist: (i64, &str)) -> Track {
    Track {
        id: TrackId(id),
        title: title.to_owned(),
        artists: vec![ArtistRef {
            id: ArtistId(artist.0),
            name: artist.1.to_owned(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: Some(2024),
        genres: Vec::new(),
        duration_ms: 180_000 + (id as u32 % 60) * 1000,
        cover: None,
        versions: Vec::new(),
        state: TrackState {
            liked: id % 3 == 0,
            rating: Some((id % 5 + 1) as u8),
            play_count: (id % 17) as u32,
            added_at: 1_700_000_000_000 + id * 60_000,
            ..TrackState::default()
        },
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn on_album(mut track: Track, album: (i64, &str), disc: u16, number: u16) -> Track {
    track.album = Some(AlbumRef {
        id: AlbumId(album.0),
        title: album.1.to_owned(),
    });
    track.disc_no = Some(disc);
    track.track_no = Some(number);
    track
}

fn album(id: i64, title: &str, artist: Option<(i64, &str)>, compilation: bool) -> Album {
    Album {
        id: AlbumId(id),
        title: title.to_owned(),
        artist: artist.map(|artist| ArtistRef {
            id: ArtistId(artist.0),
            name: artist.1.to_owned(),
        }),
        year: Some(2024),
        cover: None,
        track_count: 0,
        duration_ms: 0,
        compilation,
        added_at: 1_700_000_000_000,
    }
}

fn artist(id: i64, name: &str) -> Artist {
    Artist {
        id: ArtistId(id),
        name: name.to_owned(),
        album_count: 2,
        track_count: 6,
        cover: None,
    }
}

fn sample_album_detail() -> AlbumDetail {
    let name = (1, "The Midnight Ensemble");
    let disc_one = vec![
        on_album(track(1, "First Light", name), (1, "Nocturne in Amber"), 1, 1),
        on_album(track(2, "Amber Rooms", name), (1, "Nocturne in Amber"), 1, 2),
        on_album(track(3, "Slow Motion", name), (1, "Nocturne in Amber"), 1, 3),
    ];
    let disc_two = vec![
        on_album(track(4, "Afterglow", name), (1, "Nocturne in Amber"), 2, 1),
        on_album(track(5, "Last Train", name), (1, "Nocturne in Amber"), 2, 2),
    ];
    let mut album = album(1, "Nocturne in Amber", Some(name), false);
    album.track_count = 5;
    album.duration_ms = disc_one
        .iter()
        .chain(disc_two.iter())
        .map(|track| u64::from(track.duration_ms))
        .sum();
    AlbumDetail {
        album,
        discs: vec![disc_one, disc_two],
    }
}

fn sample_artist_detail() -> ArtistDetail {
    let mut detail = sample_album_detail();
    let top = detail.discs.remove(0);
    let own = detail.album;
    let mut second = album(2, "Quiet Signals", Some((1, "The Midnight Ensemble")), false);
    second.track_count = 3;
    second.duration_ms = 540_000;
    let mut guest = album(3, "Late Collaborations", Some((2, "Guest Voices")), true);
    guest.track_count = 2;
    guest.duration_ms = 400_000;
    ArtistDetail {
        artist: artist(1, "The Midnight Ensemble"),
        albums: vec![own, second],
        appears_on: vec![guest],
        top,
    }
}

fn click_row(cx: &mut VisualTestContext, row: usize, modifiers: Modifiers) {
    cx.update(|window, cx| window.click_with_modifiers(("track-row", row), modifiers, cx));
    frame(cx);
}

fn row_label(cx: &mut VisualTestContext, row: usize) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(("track-row", row))
            .and_then(|snapshot| snapshot.label().map(str::to_owned))
    })
}

fn answer_tracks_page(engine: &FakeEngine, offset: usize, total: usize, title: impl Fn(usize) -> String) {
    let end = (offset + 200).min(total);
    let items = (offset..end)
        .map(|index| track(index as i64 + 1, &title(index), (1, "The Testers")))
        .collect();
    engine.answer(
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
            offset: offset as u32,
            limit: 200,
        },
        QueryResult::Tracks(TrackPage {
            items,
            total: total as u32,
            offset: offset as u32,
        }),
    );
}

fn asked_offset_400(engine: &FakeEngine) -> usize {
    engine
        .asked()
        .iter()
        .filter(|query| matches!(query, Query::Tracks { offset: 400, .. }))
        .count()
}

#[gpui_kit::test]
fn double_click_plays_from_here(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 5,
        albums: 0,
        artists: 0,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    let tracks = vec![
        track(1, "Alpha", (1, "The Testers")),
        track(2, "Bravo", (2, "The Testers")),
        track(3, "Charlie", (3, "The Testers")),
        track(4, "Delta", (4, "The Testers")),
        track(5, "Echo", (5, "The Testers")),
    ];
    answer_tracks_page_with(&engine, &tracks);
    let sorted = TrackSort {
        by: TrackSortKey::Artist,
        descending: true,
    };
    let sorted_tracks = vec![
        tracks[3].clone(),
        tracks[1].clone(),
        tracks[4].clone(),
        tracks[0].clone(),
        tracks[2].clone(),
    ];
    engine.answer(
        Query::Tracks {
            filter: TrackFilter::All,
            sort: sorted,
            offset: 0,
            limit: 200,
        },
        QueryResult::Tracks(TrackPage {
            items: sorted_tracks,
            total: 5,
            offset: 0,
        }),
    );
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Tracks, None));

    cx.update(|window, cx| window.double_click(("track-row", 0usize), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default(),
            },
            start: Start::Song { id: TrackId(1) },
            shuffle: None,
        }))
    );

    cx.update(|window, cx| window.click(("icon-sort", 3usize), cx));
    frame(cx);
    frame(cx);
    assert!(
        engine.asked().iter().any(|query| {
            matches!(
                query,
                Query::Tracks {
                    sort,
                    offset: 0,
                    ..
                } if *sort == sorted
            )
        }),
        "sorting asks again in the new order: {:?}",
        engine.asked()
    );

    cx.update(|window, cx| window.double_click(("track-row", 1usize), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::List {
                filter: TrackFilter::All,
                sort: sorted,
            },
            start: Start::Song { id: TrackId(2) },
            shuffle: None,
        }))
    );

    cx.executor().advance_clock(Duration::from_millis(600));
    frame(cx);
    let saved = engine
        .intents()
        .into_iter()
        .find_map(|intent| match intent {
            Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui(name),
                value,
            }) if name.as_str() == "tracks" => Some(value),
            _ => None,
        })
        .expect("the sort is remembered under ui.tracks");
    assert_eq!(saved["sort"]["column"].as_str(), Some("artist"));
    assert_eq!(saved["sort"]["descending"].as_bool(), Some(true));
}

fn open_paged_songs(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 1001,
        ..LibrarySlice::default()
    });
    for offset in [0, 1000] {
        answer_tracks_page(&engine, offset, 1001, |index| format!("Track {index}"));
    }
    let (_, cx) = open(cx, engine, at(RouteKind::Tracks, None));
    frame(cx);
    cx
}

#[gpui_kit::test]
fn songs_pagination_follows_the_filter_and_changes_pages(cx: &mut TestAppContext) {
    let cx = open_paged_songs(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, &t!("kit.songs", count = 1001)));
    assert!(contains_text(&shown, &t!("kit.page-position", current = 1, count = 2)));
    assert!(named(&shown, "Button", &t!("kit.page-next")));
    cx.update(|window, cx| {
        let filter = window.find("tracks-filter").bounds();
        let first = window.find("pagination-first").bounds();
        let last = window.find("pagination-last").bounds();
        assert!(filter.right() <= first.left() && first.left() - filter.right() <= px(16.));
        assert_eq!(filter.center().y, first.center().y);
        assert_eq!(first.center().y, last.center().y);
        assert!(last.bottom() <= window.find(("track-row", 0usize)).bounds().top());
        window.click("pagination-next", cx);
    });
    frame(cx);
    frame(cx);
    assert!(row_label(cx, 1000).is_some_and(|label| label.contains("Track 1000")));
    assert!(contains_text(
        &tree_nodes(cx),
        &t!("kit.page-position", current = 2, count = 2)
    ));
    cx.update(|window, cx| window.click("pagination-previous", cx));
    frame(cx);
    frame(cx);
    assert!(row_label(cx, 0).is_some());
}

#[gpui_kit::test]
fn narrow_songs_wrap_pagination_above_the_table(cx: &mut TestAppContext) {
    let cx = open_paged_songs(cx);
    cx.simulate_resize(Size {
        width: px(320.),
        height: px(640.),
    });
    frame(cx);
    frame(cx);
    cx.update(|window, _| {
        let filter = window.find("tracks-filter").bounds();
        let first = window.find("pagination-first").bounds();
        let last = window.find("pagination-last").bounds();
        assert!(filter.bottom() <= first.top());
        assert_eq!(first.center().y, last.center().y);
        assert!(first.left() >= px(0.) && last.right() <= window.viewport_size().width);
        assert!(last.bottom() <= window.find(("track-row", 0usize)).bounds().top());
    });
}

#[gpui_kit::test]
fn narrow_songs_keep_the_title_when_desktop_sorts_by_artist(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 1,
        ..LibrarySlice::default()
    });
    engine.set_settings(SettingsSlice {
        values: Arc::new(
            [(
                SettingKey::Ui("tracks".into()),
                serde_json::json!({"sort": {"column": "artist", "descending": true}}),
            )]
            .into(),
        ),
        ..SettingsSlice::default()
    });
    answer_tracks_page_with(&engine, &[track(1, "Alpha", (1, "The Testers"))]);
    let (_, cx) = open(cx, engine, at(RouteKind::Tracks, None));
    cx.simulate_resize(Size {
        width: px(390.),
        height: px(800.),
    });
    frame(cx);
    frame(cx);
    assert!(row_label(cx, 0).is_some_and(|label| label.contains("Alpha")));
    cx.update(|window, _| {
        assert!(window.try_find("tracks-filter").is_some());
        assert!(window.try_find("pagination-next").is_none());
    });
}

/// Whoever has arranged the columns finds them the same under every filter.
#[gpui_kit::test]
fn every_filter_of_the_songs_has_the_same_columns(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 5,
        ..LibrarySlice::default()
    });
    engine.set_settings(SettingsSlice {
        values: Arc::new(
            [(
                SettingKey::Ui("tracks".into()),
                serde_json::json!({"sort": {"column": "artist", "descending": true}}),
            )]
            .into(),
        ),
        ..SettingsSlice::default()
    });
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Tracks, None));
    cx.update(|window, cx| window.click("tracks-filter", cx));
    frame(cx);
    key(cx, "down down enter");
    let sort = TrackSort {
        by: TrackSortKey::Artist,
        descending: true,
    };
    for wanted in [TrackFilter::All, TrackFilter::Liked] {
        assert!(
            engine.asked().iter().any(
                |query| matches!(query, Query::Tracks { filter, sort: by, .. } if *filter == wanted && *by == sort)
            ),
            "{wanted:?}: {:?}",
            engine.asked()
        );
    }
}

fn answer_tracks_page_with(engine: &FakeEngine, tracks: &[Track]) {
    engine.answer(
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
            offset: 0,
            limit: 200,
        },
        QueryResult::Tracks(TrackPage {
            items: tracks.to_vec(),
            total: tracks.len() as u32,
            offset: 0,
        }),
    );
}

#[gpui_kit::test]
fn album_table_selects_filters_and_plays_in_display_order(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut detail = sample_album_detail();
    detail.discs.truncate(1);
    for (track, no) in detail.discs[0].iter_mut().zip([4, 7, 11]) {
        track.track_no = Some(no);
    }
    engine.answer(Query::Album { id: AlbumId(1) }, QueryResult::Album(detail));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Album, Some(1)));
    frame(cx);
    let shown = tree_nodes(cx);
    for number in ["1", "2", "3"] {
        assert!(contains_text(&shown, number));
    }
    assert!(!contains_text(&shown, "11"));
    let before_click = engine.intents();
    cx.update(|w, c| w.click(("album-track-2", 1usize), c));
    frame(cx);
    assert_eq!(engine.intents(), before_click);
    cx.update(|w, c| w.double_click(("album-track-2", 1usize), c));
    frame(cx);
    assert_eq!(
        cx.update(|w, _| w.find(("album-track-2", 1usize)).selected()),
        Some(true)
    );
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Album(AlbumId(1)),
            start: Start::Song { id: TrackId(2) },
            shuffle: None
        }))
    );
    let before = engine.intents();
    cx.update(|w, c| w.click(("detail-check", 0usize), c));
    frame(cx);
    assert_eq!(engine.intents(), before);
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(2), TrackId(1)]),
            start: Start::First,
            shuffle: None
        }))
    );
    cx.update(|w, c| w.click("detail-sort-title", c));
    frame(cx);
    assert!(cx.update(|w, _| w.try_find(("album-track-2", 0usize)).is_some()));
    cx.update(|w, c| w.click("detail-filter", c));
    cx.simulate_input("slow");
    frame(cx);
    assert!(cx.update(|w, _| w.try_find(("album-track-3", 0usize)).is_some()));
    assert!(!contains_text(&tree_nodes(cx), "First Light"));
}

#[gpui_kit::test]
fn album_groups_by_disc(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 5,
        albums: 1,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    let detail = sample_album_detail();
    engine.answer(Query::Album { id: AlbumId(1) }, QueryResult::Album(detail));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Album, Some(1)));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Disc 1"), "{shown:?}");
    assert!(contains_text(&shown, "Disc 2"), "{shown:?}");
    assert!(contains_text(&shown, "First Light"));
    assert!(contains_text(&shown, "Afterglow"));
    assert!(contains_text(&shown, "Nocturne in Amber"));
    assert!(named(&shown, "Link", "The Midnight Ensemble"));

    cx.update(|window, cx| window.click("album-play", cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Album(AlbumId(1)),
            start: Start::First,
            shuffle: None,
        }))
    );
    cx.update(|window, cx| window.click("album-shuffle", cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Album(AlbumId(1)),
            start: Start::First,
            shuffle: Some(ShuffleMode::Tracks),
        }))
    );

    let mut single = sample_album_detail();
    let one = single.discs.into_iter().flatten().collect::<Vec<_>>();
    single.discs = vec![one];
    engine.answer(Query::Album { id: AlbumId(1) }, QueryResult::Album(single));
    engine.set_library(LibrarySlice {
        tracks: 5,
        albums: 1,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 2,
    });
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(!contains_text(&shown, "Disc 1"), "one disc has no header: {shown:?}");
    assert!(!contains_text(&shown, "Disc 2"), "one disc has no header: {shown:?}");
    assert!(contains_text(&shown, "First Light"));
    assert!(contains_text(&shown, "Afterglow"));
}

#[gpui_kit::test]
fn long_album_only_draws_visible_tracks(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut detail = sample_album_detail();
    detail
        .discs
        .push((6..=1000).map(|id| track(id, "Later", (1, "Ensemble"))).collect());
    engine.answer(Query::Album { id: AlbumId(1) }, QueryResult::Album(detail));
    let (_, cx) = open(cx, engine, at(RouteKind::Album, Some(1)));
    frame(cx);
    cx.update(|window, _| {
        assert!(window.try_find(("album-track-1", 0usize)).is_some());
        assert!(window.try_find(("album-track-1000", 999usize)).is_none());
    });
}

#[gpui_kit::test]
fn artist_page_sections(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 6,
        albums: 2,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.answer(
        Query::Artist { id: ArtistId(1) },
        QueryResult::Artist(sample_artist_detail()),
    );
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Artist, Some(1)));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Top songs"), "{shown:?}");
    assert!(contains_text(&shown, "Albums"), "{shown:?}");
    assert!(contains_text(&shown, "Appears on"), "{shown:?}");
    assert!(contains_text(&shown, "The Midnight Ensemble"));
    assert!(contains_text(&shown, "First Light"));
    assert!(contains_text(&shown, "Nocturne in Amber"));
    assert!(contains_text(&shown, "Quiet Signals"));
    assert!(contains_text(&shown, "Late Collaborations"));
    assert!(named(&shown, "Button", "Play"));

    engine.answer(
        Query::ArtistBio { id: ArtistId(1) },
        QueryResult::ArtistBio(Some("A coastal quartet.".into())),
    );
    cx.update(|window, cx| window.click("artist-bio", cx));
    frame(cx);
    assert!(contains_text(&tree_nodes(cx), "A coastal quartet."));
    cx.update(|window, cx| window.click("artist-play", cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Artist(ArtistId(1)),
            start: Start::First,
            shuffle: None,
        }))
    );
}

#[gpui_kit::test]
fn compilation_shows_track_artists(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 2,
        albums: 1,
        artists: 2,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    let first = on_album(track(1, "Duet One", (10, "Mira")), (5, "Shared Stage"), 1, 1);
    let second = on_album(track(2, "Duet Two", (11, "Juno")), (5, "Shared Stage"), 1, 2);
    let mut compilation = album(5, "Shared Stage", None, true);
    compilation.track_count = 2;
    compilation.duration_ms = u64::from(first.duration_ms) + u64::from(second.duration_ms);
    let detail = AlbumDetail {
        album: compilation,
        discs: vec![vec![first, second]],
    };
    engine.answer(Query::Album { id: AlbumId(5) }, QueryResult::Album(detail));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Album, Some(5)));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Duet One"), "{shown:?}");
    assert!(contains_text(&shown, "Duet Two"));
    assert!(
        contains_text(&shown, "Mira"),
        "the first track's artist shows: {shown:?}"
    );
    assert!(
        contains_text(&shown, "Juno"),
        "the second track's artist shows: {shown:?}"
    );
    assert!(contains_text(&shown, "Various artists"));
}

#[gpui_kit::test]
fn revision_change_refetches_and_keeps_scroll(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 600,
        albums: 0,
        artists: 0,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    for offset in [0, 200, 400] {
        answer_tracks_page(&engine, offset, 600, |index| format!("Track {index}"));
    }
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Tracks, None));
    click_row(cx, 0, Modifiers::default());
    key(cx, "end");
    cx.executor().advance_clock(Duration::from_millis(60));
    frame(cx);
    frame(cx);
    let label = row_label(cx, 599).expect("the last row is painted");
    assert!(label.contains("Track 599"), "{label}");
    assert!(row_label(cx, 0).is_none(), "the first row has scrolled away");

    let before = asked_offset_400(&engine);
    answer_tracks_page(&engine, 400, 600, |index| format!("Revised {index}"));
    engine.set_library(LibrarySlice {
        tracks: 600,
        albums: 0,
        artists: 0,
        total_ms: 0,
        analysed: 0,
        revision: 2,
    });
    frame(cx);
    frame(cx);
    assert!(asked_offset_400(&engine) > before, "the visible page is read again");
    let label = row_label(cx, 599).expect("the scrolled-to row is kept");
    assert!(label.contains("Revised 599"), "{label}");
    assert!(row_label(cx, 0).is_none(), "the scroll place is kept");
}

#[gpui_kit::test]
fn empty_library_shows_a_way_to_add_music(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Tracks, None));
    let title = t!("library.empty-title").to_string();
    let help = t!("library.empty-help").to_string();
    let action = t!("library.empty-action").to_string();
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, &title), "{shown:?}");
    assert!(contains_text(&shown, &help), "{shown:?}");
    assert!(named(&shown, "Button", &action), "{shown:?}");

    engine.set_sources(SourcesSlice {
        sources: vec![source_status()],
        ..Default::default()
    });
    answer_tracks_page_with(&engine, &[]);
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(!named(&shown, "Button", &action), "a syncing source is not empty");

    engine.set_sources(SourcesSlice::default());
    frame(cx);
    frame(cx);
    cx.update(|window, cx| window.click("library-add-music", cx));
    frame(cx);
    assert_eq!(cx.update(|_, cx| ui.nav.current(cx)), at(RouteKind::Sources, None));
}

fn source_status() -> SourceStatus {
    SourceStatus {
        config: SourceConfig {
            id: SourceId(1),
            kind: SourceKind::Local,
            name: "Music".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: Value::Null,
        },
        state: SourceState::Syncing {
            done: 0,
            total: Some(10),
        },
        tracks: 0,
        last_sync_at: None,
        capabilities: Capabilities::empty(),
    }
}

fn sample_songs() -> Vec<Track> {
    const TITLES: [&str; 18] = [
        "Morning Rain",
        "Amber Skies",
        "Slow Motion",
        "First Light",
        "Night Market",
        "Paper Moon",
        "Quiet Signals",
        "Last Train",
        "Afterglow",
        "Silver Lining",
        "Blue Hour",
        "Soft Landing",
        "Open Road",
        "Golden Hour",
        "Distant Bells",
        "Evening Glow",
        "Still Water",
        "New Day",
    ];
    const ARTISTS: [&str; 4] = ["The Midnight Ensemble", "Guest Voices", "Mira", "Juno"];
    const ALBUMS: [&str; 3] = ["Nocturne in Amber", "Quiet Signals", "Late Collaborations"];
    TITLES
        .iter()
        .enumerate()
        .map(|(index, title)| {
            let mut song = track(index as i64 + 1, title, ((index % 4) as i64 + 1, ARTISTS[index % 4]));
            song.album = Some(AlbumRef {
                id: AlbumId((index % 3) as i64 + 1),
                title: ALBUMS[index % 3].to_owned(),
            });
            song.duration_ms = 165_000 + index as u32 * 7_000;
            song
        })
        .collect()
}

#[test]
fn paged_songs_header() {
    shot("library/paged-songs", DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = FakeEngine::new();
        engine.set_library(LibrarySlice {
            tracks: 1001,
            ..Default::default()
        });
        answer_tracks_page(&engine, 0, 1001, |index| format!("Track {index}"));
        screenshot(window, cx, engine, at(RouteKind::Tracks, None))
    });
}

#[test]
fn songs_page_in_dark() {
    au_ui_kit::testing::shot_after(
        "library/songs-dark",
        DESKTOP,
        ThemeMode::Dark,
        |window, cx| {
            let engine = FakeEngine::new();
            let songs = sample_songs();
            engine.set_library(LibrarySlice {
                tracks: songs.len() as u32,
                albums: 3,
                artists: 4,
                total_ms: 0,
                analysed: 0,
                revision: 1,
            });
            engine.answer(
                Query::Tracks {
                    filter: TrackFilter::All,
                    sort: TrackSort::default(),
                    offset: 0,
                    limit: 200,
                },
                QueryResult::Tracks(TrackPage {
                    items: songs.clone(),
                    total: songs.len() as u32,
                    offset: 0,
                }),
            );
            screenshot(window, cx, engine, at(RouteKind::Tracks, None))
        },
        |window, cx| {
            window.click(("tracks-check", 1usize), cx);
            window.click(("tracks-check", 3usize), cx);
        },
    );
}

#[test]
fn album_page_in_dark_and_light() {
    for (name, mode) in [("dark", ThemeMode::Dark), ("light", ThemeMode::Light)] {
        let shot_name = format!("library/album-{name}");
        shot(&shot_name, DESKTOP, mode, |window, cx| {
            let engine = FakeEngine::new();
            engine.set_library(LibrarySlice {
                tracks: 5,
                albums: 1,
                artists: 1,
                total_ms: 0,
                analysed: 0,
                revision: 1,
            });
            engine.answer(
                Query::Album { id: AlbumId(1) },
                QueryResult::Album(sample_album_detail()),
            );
            screenshot(window, cx, engine, at(RouteKind::Album, Some(1)))
        });
    }
}

#[test]
fn album_page_in_narrow_window() {
    shot(
        "library/album-narrow",
        Size {
            width: px(420.0),
            height: px(800.0),
        },
        ThemeMode::Dark,
        |window, cx| {
            let engine = FakeEngine::new();
            engine.set_library(LibrarySlice {
                tracks: 5,
                albums: 1,
                artists: 1,
                total_ms: 0,
                analysed: 0,
                revision: 1,
            });
            engine.answer(
                Query::Album { id: AlbumId(1) },
                QueryResult::Album(sample_album_detail()),
            );
            screenshot(window, cx, engine, at(RouteKind::Album, Some(1)))
        },
    );
}

#[test]
fn artist_page_in_dark() {
    shot("library/artist-dark", DESKTOP, ThemeMode::Dark, |window, cx| {
        let engine = FakeEngine::new();
        engine.set_library(LibrarySlice {
            tracks: 5,
            albums: 2,
            artists: 1,
            total_ms: 0,
            analysed: 0,
            revision: 1,
        });
        engine.answer(
            Query::Artist { id: ArtistId(1) },
            QueryResult::Artist(sample_artist_detail()),
        );
        screenshot(window, cx, engine, at(RouteKind::Artist, Some(1)))
    });
}

#[test]
fn empty_library_in_light() {
    shot("library/empty-light", DESKTOP, ThemeMode::Light, |window, cx| {
        screenshot(window, cx, FakeEngine::new(), at(RouteKind::Tracks, None))
    });
}

#[gpui_kit::test]
fn checkboxes_accumulate_in_click_order_and_select_all(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 5,
        revision: 1,
        ..Default::default()
    });
    answer_tracks_page(&engine, 0, 5, |i| format!("Song {i}"));
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Tracks, None));
    let selected = |cx: &mut VisualTestContext, i: usize| {
        cx.update(|window, _| window.find(("track-row", i)).selected()) == Some(true)
    };
    for index in [3usize, 0, 2, 0] {
        cx.update(|window, cx| window.click(("tracks-check", index), cx));
        frame(cx);
    }
    assert!(selected(cx, 3) && selected(cx, 2) && !selected(cx, 0));
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(4), TrackId(3)]),
            start: Start::First,
            shuffle: None,
        }))
    );
    for on in [true, false] {
        cx.update(|window, cx| window.click("tracks-check-all", cx));
        frame(cx);
        assert!((0..5).all(|i| selected(cx, i) == on));
    }
}

#[gpui_kit::test]
fn artist_grid_selects_thumbnails_and_opens_captions(cx: &mut TestAppContext) {
    use au_contracts::engine::ArtistPage;
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 10,
        artists: 3,
        revision: 1,
        ..Default::default()
    });
    engine.answer(
        Query::Artists { offset: 0, limit: 200 },
        QueryResult::Artists(ArtistPage {
            items: vec![artist(1, "One"), artist(2, "Two"), artist(3, "Three")],
            total: 3,
            offset: 0,
        }),
    );
    for id in [1, 2, 3] {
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
                items: vec![track(id, "Song", (id, "Artist"))],
                offset: 0,
                total: 1,
            }),
        );
    }
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Artists, None));
    let selected = |cx: &mut VisualTestContext, i: usize| {
        cx.update(|window, _| window.find(("grid-tile", i)).selected()) == Some(true)
    };
    assert!(cx.update(|w, _| w.try_find(("grid-check", 0usize)).is_none()));
    cx.update(|w, c| w.click(("grid-tile", 2usize), c));
    frame(cx);
    cx.update(|w, c| w.click(("grid-check", 0usize), c));
    frame(cx);
    assert!(selected(cx, 2) && selected(cx, 0) && !selected(cx, 1));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)).kind, RouteKind::Artists);
    cx.update(|w, c| w.right_click(("grid-tile", 0usize), c));
    frame(cx);
    key(cx, "down");
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(3), TrackId(1)]),
            start: Start::First,
            shuffle: None,
        }))
    );
    // Shift adds the remaining artist without changing the earlier pick order.
    cx.update(|w, c| {
        w.click_with_modifiers(
            ("grid-tile", 2usize),
            Modifiers {
                shift: true,
                ..Default::default()
            },
            c,
        )
    });
    frame(cx);
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(3), TrackId(1), TrackId(2)]),
            start: Start::First,
            shuffle: None,
        }))
    );
    key(cx, "escape");
    cx.update(|w, c| w.click(("grid-tile", 0usize), c));
    frame(cx);
    // Right-click outside the selection targets the new artist alone.
    cx.update(|w, c| w.right_click(("grid-tile", 1usize), c));
    frame(cx);
    key(cx, "down down");
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::PlayNext {
            what: PlayTarget::Artist(ArtistId(2)),
        }))
    );
    assert_eq!(cx.update(|w, _| w.find(("grid-tile", 1usize)).selected()), Some(true));
    cx.update(|w, c| w.click(("grid-tile", 1usize), c));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Artist, Some(2)));
}

#[gpui_kit::test]
fn album_grid_range_and_context_actions_use_selection_order(cx: &mut TestAppContext) {
    use au_contracts::engine::{AlbumFilter, AlbumPage, AlbumSort};
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 3,
        albums: 3,
        revision: 1,
        ..Default::default()
    });
    let albums: Vec<_> = (1..=3).map(|id| album(id, "Album", None, false)).collect();
    for item in &albums {
        engine.answer(
            Query::Album { id: item.id },
            QueryResult::Album(AlbumDetail {
                album: item.clone(),
                discs: vec![vec![track(item.id.0, "Song", (1, "Band"))]],
            }),
        );
    }
    engine.answer(
        Query::Albums {
            filter: AlbumFilter::All,
            sort: AlbumSort::default(),
            offset: 0,
            limit: 200,
        },
        QueryResult::Albums(AlbumPage {
            items: albums,
            offset: 0,
            total: 3,
        }),
    );
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Albums, None));
    assert!(cx.update(|w, _| w.try_find(("grid-check", 0usize)).is_none()));
    cx.update(|w, c| w.click(("grid-tile", 2usize), c));
    frame(cx);
    cx.update(|w, c| {
        w.click_with_modifiers(
            ("grid-tile", 0usize),
            Modifiers {
                shift: true,
                ..Default::default()
            },
            c,
        )
    });
    frame(cx);
    for i in 0..3usize {
        assert_eq!(cx.update(|w, _| w.find(("grid-tile", i)).selected()), Some(true));
    }
    cx.update(|w, c| w.right_click(("grid-tile", 1usize), c));
    frame(cx);
    key(cx, "down down down");
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Append {
            what: PlayTarget::Tracks(vec![TrackId(3), TrackId(2), TrackId(1)])
        }))
    );
    // Start a fresh keyboard selection. Clicking a selected cover now opens it.
    key(cx, "escape");
    frame(cx);
    cx.update(|w, c| w.click(("grid-tile", 0usize), c));
    frame(cx);
    key(cx, "ctrl-right ctrl-right ctrl-space");
    assert_eq!(cx.update(|w, _| w.find(("grid-tile", 2usize)).selected()), Some(true));
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(1), TrackId(3)]),
            start: Start::First,
            shuffle: None,
        }))
    );
    let before = engine.intents();
    engine.refuse(
        Query::Album { id: AlbumId(3) },
        au_contracts::error::CoreError::new(au_contracts::error::ErrorCode::NotFound, "album"),
    );
    key(cx, "enter");
    frame(cx);
    assert_eq!(engine.intents(), before, "never start a partial group");
    // Both 0 and 2 are selected; plain-clicking caption 0 narrows to 0 first, then opens on the next click.
    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Albums, None));
    assert_eq!(cx.update(|w, _| w.find(("grid-tile", 0usize)).selected()), Some(true));
    assert_eq!(cx.update(|w, _| w.find(("grid-tile", 2usize)).selected()), Some(false));
    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Album, Some(1)));
}

#[gpui_kit::test]
fn album_grid_title_selection_and_multi_reduce(cx: &mut TestAppContext) {
    use au_contracts::engine::{AlbumFilter, AlbumPage, AlbumSort};
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 3,
        albums: 3,
        revision: 1,
        ..Default::default()
    });
    let albums: Vec<_> = (1..=3).map(|id| album(id, "Album", None, false)).collect();
    engine.answer(
        Query::Albums {
            filter: AlbumFilter::All,
            sort: AlbumSort::default(),
            offset: 0,
            limit: 200,
        },
        QueryResult::Albums(AlbumPage {
            items: albums,
            offset: 0,
            total: 3,
        }),
    );
    let (ui, cx) = open(cx, engine, at(RouteKind::Albums, None));
    let selected = |cx: &mut VisualTestContext, i: usize| {
        cx.update(|window, _| window.find(("grid-tile", i)).selected()) == Some(true)
    };
    let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 0usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Albums, None));

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 2usize), shift, c));
    frame(cx);
    assert!(selected(cx, 0) && selected(cx, 1) && selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Albums, None));

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 1usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Albums, None));

    // Plain-clicking an already-selected thumbnail during multi-selection narrows to that item.
    cx.update(|w, c| w.click(("grid-art", 0usize), c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Albums, None));

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 2usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && selected(cx, 2));

    // Plain-clicking an already-selected title during multi-selection narrows to that item.
    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Albums, None));

    // Unmodified title click outside multi-selection opens directly.
    cx.update(|w, c| w.click(("grid-caption", 1usize), c));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Album, Some(2)));
}

#[gpui_kit::test]
fn artist_grid_title_selection_and_multi_reduce(cx: &mut TestAppContext) {
    use au_contracts::engine::ArtistPage;
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 3,
        artists: 3,
        revision: 1,
        ..Default::default()
    });
    engine.answer(
        Query::Artists { offset: 0, limit: 200 },
        QueryResult::Artists(ArtistPage {
            items: vec![artist(1, "One"), artist(2, "Two"), artist(3, "Three")],
            total: 3,
            offset: 0,
        }),
    );
    let (ui, cx) = open(cx, engine, at(RouteKind::Artists, None));
    let selected = |cx: &mut VisualTestContext, i: usize| {
        cx.update(|window, _| window.find(("grid-tile", i)).selected()) == Some(true)
    };
    let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 0usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Artists, None));

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 2usize), shift, c));
    frame(cx);
    assert!(selected(cx, 0) && selected(cx, 1) && selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Artists, None));

    cx.update(|w, c| w.click(("grid-art", 1usize), c));
    frame(cx);
    assert!(!selected(cx, 0) && selected(cx, 1) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Artists, None));

    cx.update(|w, c| w.click_with_modifiers(("grid-caption", 0usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && selected(cx, 1));

    cx.update(|w, c| w.click(("grid-caption", 0usize), c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Artists, None));

    // Unmodified title click with no selection opens directly.
    key(cx, "escape");
    assert!(!selected(cx, 0));
    cx.update(|w, c| w.click(("grid-caption", 2usize), c));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), at(RouteKind::Artist, Some(3)));
}
