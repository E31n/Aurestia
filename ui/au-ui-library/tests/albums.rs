#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use au_contracts::engine::{
    AlbumDetail, AlbumFilter, AlbumPage, AlbumSort, AlbumSortKey, Intent, LibrarySlice, PlayTarget, Query, QueryResult,
    QueueIntent, SettingKey, SettingsIntent, SettingsSlice, SourceState, SourceStatus, SourcesSlice, Start,
    TrackFilter, TrackPage, TrackSort,
};
use au_contracts::ids::{AlbumId, ArtistId, SourceId, TrackId};
use au_contracts::model::{Album, ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, point, px};
use serde_json::{Value, json};

fn route(kind: RouteKind) -> Route {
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

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, start: Route) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(start.clone(), cx),
        };
        ui.share(cx);
        ui
    });
    let mut registry = Registry::default();
    au_ui_library::register(&mut registry);
    cx.update(|cx| registry.install(cx));
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let view = Registry::open(start, &open_ui, window, cx);
        Root::new(view, window, cx)
    });
    vcx.simulate_resize(DESKTOP);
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

fn make_album(id: i64, title: &str, artist: Option<(i64, &str)>, year: Option<u16>, tracks: u32) -> Album {
    Album {
        id: AlbumId(id),
        title: title.to_owned(),
        artist: artist.map(|(aid, name)| ArtistRef {
            id: ArtistId(aid),
            name: name.to_owned(),
        }),
        year,
        cover: None,
        track_count: tracks,
        duration_ms: 0,
        compilation: artist.is_none(),
        added_at: 1_700_000_000_000 + id * 1000,
    }
}

fn make_track(id: i64, title: &str) -> Track {
    Track {
        id: TrackId(id),
        title: title.to_owned(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "Mira".to_owned(),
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

fn source(id: i64, name: &str, enabled: bool) -> SourceStatus {
    SourceStatus {
        config: SourceConfig {
            id: SourceId(id),
            kind: SourceKind::Local,
            name: name.to_owned(),
            enabled,
            priority: 0,
            base_url: None,
            username: None,
            options: Value::Null,
        },
        state: SourceState::Idle,
        tracks: 3,
        last_sync_at: None,
        capabilities: Capabilities::empty(),
    }
}

fn with_albums_pref(value: Value) -> SettingsSlice {
    let mut values = BTreeMap::new();
    values.insert(SettingKey::Ui("albums-view".to_owned()), value);
    SettingsSlice {
        values: Arc::new(values),
        logins: Vec::new(),
    }
}

fn answer_albums(engine: &FakeEngine, filter: AlbumFilter, sort: AlbumSort, items: Vec<Album>) {
    let total = items.len() as u32;
    engine.answer(
        Query::Albums {
            filter,
            sort,
            offset: 0,
            limit: 200,
        },
        QueryResult::Albums(AlbumPage {
            items,
            total,
            offset: 0,
        }),
    );
}

fn saved_albums_view(engine: &FakeEngine) -> Option<Value> {
    engine.intents().into_iter().rev().find_map(|intent| match intent {
        Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(name),
            value,
        }) if name == "albums-view" => Some(value),
        _ => None,
    })
}

fn has_albums_query(engine: &FakeEngine, filter: &AlbumFilter, sort: AlbumSort) -> bool {
    engine.asked().iter().any(|query| {
        matches!(
            query,
            Query::Albums {
                filter: asked_filter,
                sort: asked_sort,
                offset: 0,
                limit: 200,
            } if asked_filter == filter && *asked_sort == sort
        )
    })
}

fn click_menu_item(cx: &mut VisualTestContext, trigger: &'static str, index: usize) {
    cx.update(|window, cx| window.click(trigger, cx));
    frame(cx);
    cx.update(|window, cx| window.within("popup-menu").click(index, cx));
    frame(cx);
    frame(cx);
}

#[gpui_kit::test]
fn albums_sort_and_reverse_query_and_save(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 12,
        albums: 2,
        artists: 2,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    let title_sort = AlbumSort::default();
    let artist_sort = AlbumSort {
        by: AlbumSortKey::Artist,
        descending: false,
    };
    let artist_desc = AlbumSort {
        by: AlbumSortKey::Artist,
        descending: true,
    };
    let added_sort = AlbumSort {
        by: AlbumSortKey::Added,
        descending: true,
    };
    answer_albums(
        &engine,
        AlbumFilter::All,
        title_sort,
        vec![make_album(1, "Alpha Record", Some((1, "Zed")), Some(2020), 8)],
    );
    answer_albums(
        &engine,
        AlbumFilter::All,
        artist_sort,
        vec![make_album(2, "Bravo Record", Some((2, "Ada")), Some(2021), 9)],
    );
    answer_albums(
        &engine,
        AlbumFilter::All,
        artist_desc,
        vec![make_album(3, "Charlie Record", Some((1, "Zed")), Some(2022), 10)],
    );
    answer_albums(
        &engine,
        AlbumFilter::All,
        added_sort,
        vec![make_album(4, "Delta Record", Some((3, "Bea")), Some(2024), 7)],
    );

    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    assert!(has_albums_query(&engine, &AlbumFilter::All, title_sort));
    assert!(saved_albums_view(&engine).is_none(), "opening must not save prefs");
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Alpha Record"), "{shown:?}");

    // Sort menu: 0 Title, 1 Artist, 2 Year, 3 Newest first, 4 Separator, 5 Reverse.
    click_menu_item(cx, "albums-sort", 1);
    assert!(has_albums_query(&engine, &AlbumFilter::All, artist_sort));
    let shown = tree_nodes(cx);
    assert!(
        contains_text(&shown, "Bravo Record") && !contains_text(&shown, "Alpha Record"),
        "grid must drop old pages on sort change: {shown:?}"
    );
    let saved = saved_albums_view(&engine).expect("sorting saves albums-view");
    assert_eq!(saved["sort"]["by"].as_str(), Some("artist"));
    assert_eq!(saved["sort"]["descending"].as_bool(), Some(false));

    click_menu_item(cx, "albums-sort", 5);
    assert!(has_albums_query(&engine, &AlbumFilter::All, artist_desc));
    let saved = saved_albums_view(&engine).expect("reversing saves albums-view");
    assert_eq!(saved["sort"]["by"].as_str(), Some("artist"));
    assert_eq!(saved["sort"]["descending"].as_bool(), Some(true));

    click_menu_item(cx, "albums-sort", 3);
    assert!(has_albums_query(&engine, &AlbumFilter::All, added_sort));
    let saved = saved_albums_view(&engine).expect("choosing newest first saves albums-view");
    assert_eq!(saved["sort"]["by"].as_str(), Some("added"));
    assert_eq!(saved["sort"]["descending"].as_bool(), Some(true));
}

#[gpui_kit::test]
fn albums_filter_sources_and_compilations(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 15,
        albums: 3,
        artists: 3,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_sources(SourcesSlice {
        sources: vec![
            source(1, "Local", true),
            source(2, "Home Server", true),
            source(3, "Old Server", false),
        ],
        ..Default::default()
    });
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![
            make_album(1, "One", Some((1, "Mira")), Some(2020), 6),
            make_album(2, "Two", Some((2, "Juno")), Some(2021), 7),
            make_album(3, "Three", None, Some(2022), 8),
        ],
    );
    answer_albums(
        &engine,
        AlbumFilter::Compilations,
        AlbumSort::default(),
        vec![make_album(3, "Three", None, Some(2022), 8)],
    );
    answer_albums(
        &engine,
        AlbumFilter::Source(SourceId(2)),
        AlbumSort::default(),
        vec![make_album(2, "Two", Some((2, "Juno")), Some(2021), 7)],
    );

    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    let three_albums = t!("kit.albums", count = 3).to_string();
    let one_album = t!("kit.albums", count = 1).to_string();
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, &three_albums), "{shown:?}");

    cx.update(|window, cx| window.click("albums-filter", cx));
    frame(cx);
    let menu = tree_nodes(cx);
    assert!(contains_text(&menu, "Local"));
    assert!(contains_text(&menu, "Home Server"));
    assert!(!contains_text(&menu, "Old Server"), "disabled source stays hidden");
    // Filter menu: 0 All albums, 1 Compilations, 2 Separator, 3 Local, 4 Home Server.
    cx.update(|window, cx| window.within("popup-menu").click(1, cx));
    frame(cx);
    frame(cx);
    assert!(has_albums_query(
        &engine,
        &AlbumFilter::Compilations,
        AlbumSort::default()
    ));
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, &one_album), "{shown:?}");

    click_menu_item(cx, "albums-filter", 4);
    assert!(has_albums_query(
        &engine,
        &AlbumFilter::Source(SourceId(2)),
        AlbumSort::default()
    ));
    let saved = saved_albums_view(&engine).expect("filtering saves albums-view");
    assert_eq!(saved["filter"]["kind"].as_str(), Some("source"));
    assert_eq!(saved["filter"]["value"].as_i64(), Some(2));

    // When only one enabled source remains, the source list is omitted.
    engine.set_sources(SourcesSlice {
        sources: vec![source(1, "Only Local", true), source(3, "Old Server", false)],
        ..Default::default()
    });
    frame(cx);
    cx.update(|window, cx| window.click("albums-filter", cx));
    frame(cx);
    let menu = tree_nodes(cx);
    assert!(!contains_text(&menu, "Only Local"), "{menu:?}");
}

#[gpui_kit::test]
fn albums_empty_filter_omits_unknown_total_and_offers_way_back(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 5,
        albums: 2,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_settings(with_albums_pref(json!({
        "filter": { "kind": "compilations" },
        "sort": { "by": "title", "descending": false },
        "layout": "grid"
    })));
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![make_album(1, "Homecoming", Some((1, "Mira")), Some(2023), 8)],
    );

    // No answer prepared for Compilations yet: the filtered count is omitted.
    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    let two_albums = t!("kit.albums", count = 2).to_string();
    let shown = tree_nodes(cx);
    assert!(
        !contains_text(&shown, &two_albums),
        "do not show unfiltered count while filtered: {shown:?}"
    );

    answer_albums(&engine, AlbumFilter::Compilations, AlbumSort::default(), Vec::new());
    engine.set_library(LibrarySlice {
        tracks: 5,
        albums: 2,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 2,
    });
    frame(cx);
    frame(cx);
    let empty_help = t!("library.albums-filter-empty-help").to_string();
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, &empty_help), "{shown:?}");

    cx.update(|window, cx| window.click("albums-show-all", cx));
    frame(cx);
    frame(cx);
    assert!(has_albums_query(&engine, &AlbumFilter::All, AlbumSort::default()));
    let saved = saved_albums_view(&engine).expect("resetting filter saves albums-view");
    assert_eq!(saved["filter"]["kind"].as_str(), Some("all"));
}

#[gpui_kit::test]
fn albums_prefs_restore_without_saving(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 4,
        albums: 1,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    let sort = AlbumSort {
        by: AlbumSortKey::Year,
        descending: true,
    };
    engine.set_settings(with_albums_pref(json!({
        "sort": { "by": "year", "descending": true },
        "filter": { "kind": "compilations" },
        "layout": "list"
    })));
    answer_albums(
        &engine,
        AlbumFilter::Compilations,
        sort,
        vec![make_album(7, "Saved List Album", None, Some(2019), 5)],
    );

    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    assert!(has_albums_query(&engine, &AlbumFilter::Compilations, sort));
    assert!(saved_albums_view(&engine).is_none(), "loading must not save prefs");
    assert!(cx.update(|window, _| window.try_find("album-list").is_some()));
}

#[gpui_kit::test]
fn albums_broken_filter_keeps_valid_layout(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 4,
        albums: 1,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_settings(with_albums_pref(json!({
        "filter": { "kind": "unknown" },
        "layout": "list"
    })));
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![make_album(1, "Fallback Album", Some((1, "Mira")), None, 0)],
    );
    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    assert!(has_albums_query(&engine, &AlbumFilter::All, AlbumSort::default()));
    assert!(cx.update(|window, _| window.try_find("album-list").is_some()));
    assert!(saved_albums_view(&engine).is_none());
}

#[gpui_kit::test]
fn albums_invalid_json_falls_back_quietly(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 4,
        albums: 1,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_settings(with_albums_pref(json!("broken")));
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![make_album(1, "Default Album", Some((1, "Mira")), None, 0)],
    );
    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    assert!(has_albums_query(&engine, &AlbumFilter::All, AlbumSort::default()));
    assert!(cx.update(|window, _| window.try_find("album-list").is_none()));
    assert!(saved_albums_view(&engine).is_none());
}

#[gpui_kit::test]
fn albums_list_shows_fields_and_opens_on_click(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 10,
        albums: 2,
        artists: 2,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_settings(with_albums_pref(json!({ "layout": "list" })));
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![
            Album {
                duration_ms: 3_725_000,
                ..make_album(1, "Amber Nights", Some((1, "Mira")), Some(1999), 10)
            },
            make_album(2, "Quiet Echo", Some((2, "Juno")), None, 0),
        ],
    );

    let (ui, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    let ten_songs = t!("kit.songs", count = 10).to_string();
    let zero_songs = t!("kit.songs", count = 0).to_string();
    let first_label = cx
        .update(|window, _| window.find(("album-list-row", 0usize)).label().map(str::to_owned))
        .expect("first row has label");
    assert!(first_label.contains("Amber Nights"), "{first_label}");
    assert!(first_label.contains("Mira"), "{first_label}");
    assert!(first_label.contains("1999"), "{first_label}");
    assert!(first_label.contains(&ten_songs), "{first_label}");
    assert!(first_label.contains("1:02:05"), "{first_label}");

    let second_label = cx
        .update(|window, _| window.find(("album-list-row", 1usize)).label().map(str::to_owned))
        .expect("second row has label");
    assert!(second_label.contains("Quiet Echo"), "{second_label}");
    assert!(second_label.contains("Juno"), "{second_label}");
    assert!(!second_label.contains(&zero_songs), "{second_label}");
    assert!(!second_label.contains("0:00"), "{second_label}");

    assert!(cx.update(|w, _| w.try_find(("album-list-check", 0usize)).is_none()));
    cx.update(|window, cx| window.click(("album-list-cover", 0usize), cx));
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));
    cx.update(|window, cx| {
        let cover = window.find(("album-list-cover", 1usize)).bounds();
        let check = window.find(("album-list-check", 1usize)).bounds();
        assert!(check.is_contained_within(&cover));
        assert!(check.right() < cover.center().x && check.top() > cover.center().y);
        window.click(("album-list-check", 1usize), cx);
    });
    frame(cx);
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));
    assert_eq!(
        cx.update(|w, _| w.find(("album-list-row", 1usize)).selected()),
        Some(true)
    );
    cx.update(|w, c| w.click(("album-list-check", 1usize), c));
    frame(cx);
    assert_eq!(
        cx.update(|w, _| w.find(("album-list-row", 1usize)).selected()),
        Some(false)
    );
    assert_eq!(
        cx.update(|w, _| w.find(("album-list-row", 0usize)).selected()),
        Some(true)
    );
    cx.update(|w, c| w.right_click(("album-list-row", 0usize), c));
    frame(cx);
    cx.simulate_keystrokes("down down down enter");
    frame(cx);
    assert!(matches!(
        engine.intents().last(),
        Some(Intent::Queue(QueueIntent::Append {
            what: PlayTarget::Album(AlbumId(1))
        }))
    ));
    cx.update(|window, cx| window.click(("album-list-row", 0usize), cx));
    frame(cx);
    assert_eq!(
        cx.update(|_, cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(1),
            text: None,
        }
    );
}

#[gpui_kit::test]
fn disc_actions_keep_the_tagged_disc_and_album_order(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let detail = AlbumDetail {
        album: make_album(8, "Three Parts", Some((1, "Mira")), Some(2024), 0),
        discs: vec![
            vec![make_track(10, "First")],
            vec![
                Track {
                    disc_no: Some(3),
                    track_no: Some(4),
                    ..make_track(9, "Prelude")
                },
                Track {
                    disc_no: Some(3),
                    track_no: Some(7),
                    ..make_track(2, "Finale")
                },
            ],
        ],
    };
    engine.answer(Query::Album { id: AlbumId(8) }, QueryResult::Album(detail));
    let (_, cx) = open(
        cx,
        engine.clone(),
        Route {
            id: Some(8),
            ..route(RouteKind::Album)
        },
    );
    let nodes = tree_nodes(cx);
    assert!(contains_text(&nodes, "Disc 3"));
    assert!(!contains_text(&nodes, "Disc 2"));
    assert!(contains_text(&nodes, "2 songs · 6:00"));
    assert!(contains_text(&nodes, "2024 · 3 songs · 9:00"));

    let disc = PlayTarget::Tracks(vec![TrackId(9), TrackId(2)]);
    cx.update(|window, cx| window.click(("album-disc-play", 1usize), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: disc.clone(),
            start: Start::First,
            shuffle: None,
        }))
    );
    cx.update(|window, cx| window.click(("album-disc-more", 1usize), cx));
    frame(cx);
    cx.update(|window, cx| window.within("popup-menu").click(1usize, cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Append { what: disc }))
    );

    cx.update(|window, cx| window.double_click(("album-track-2", 2usize), cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Album(AlbumId(8)),
            start: Start::Song { id: TrackId(2) },
            shuffle: None,
        }))
    );
}

#[gpui_kit::test]
fn album_track_menu_targets_one_song_and_artist_link_opens_artist(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let detail = AlbumDetail {
        album: make_album(5, "Duets", Some((3, "Juno")), None, 2),
        discs: vec![vec![make_track(4, "Morning"), make_track(7, "Night")]],
    };
    engine.answer(Query::Album { id: AlbumId(5) }, QueryResult::Album(detail));
    let (ui, cx) = open(
        cx,
        engine.clone(),
        Route {
            id: Some(5),
            ..route(RouteKind::Album)
        },
    );
    let nodes = tree_nodes(cx);
    assert!(contains_text(&nodes, "Mira"));
    assert!(!contains_text(&nodes, "Disc 1"));
    cx.update(|window, cx| window.right_click(("album-track-7", 1usize), cx));
    frame(cx);
    cx.simulate_keystrokes("down down enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::PlayNext {
            what: PlayTarget::Tracks(vec![TrackId(7)]),
        }))
    );

    cx.update(|window, cx| window.click("album-artist", cx));
    frame(cx);
    assert_eq!(
        cx.read(|cx| ui.nav.current(cx)),
        Route {
            id: Some(3),
            ..route(RouteKind::Artist)
        }
    );
}

#[gpui_kit::test]
fn albums_list_opens_selected_on_enter(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 10,
        albums: 2,
        artists: 2,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_settings(with_albums_pref(json!({ "layout": "list" })));
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![
            make_album(1, "Amber Nights", Some((1, "Mira")), Some(1999), 10),
            make_album(2, "Quiet Echo", Some((2, "Juno")), None, 0),
        ],
    );

    let (ui, cx) = open(cx, engine, route(RouteKind::Albums));
    cx.update(|window, cx| window.click_at("album-list", point(px(10.0), px(300.0)), cx));
    frame(cx);
    cx.simulate_keystrokes("down down enter");
    frame(cx);
    assert_eq!(
        cx.update(|_, cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(2),
            text: None,
        }
    );
}

#[gpui_kit::test]
fn songs_filter_queries_liked_and_source(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 3,
        albums: 1,
        artists: 1,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_sources(SourcesSlice {
        sources: vec![source(1, "Local", true), source(2, "Server", true)],
        ..Default::default()
    });
    for filter in [TrackFilter::All, TrackFilter::Liked, TrackFilter::Source(SourceId(2))] {
        engine.answer(
            Query::Tracks {
                filter,
                sort: TrackSort::default(),
                offset: 0,
                limit: 200,
            },
            QueryResult::Tracks(TrackPage {
                items: vec![make_track(1, "First Song")],
                total: 1,
                offset: 0,
            }),
        );
    }

    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Tracks));
    // Songs filter menu: 0 All songs, 1 Liked songs, 2 Separator, 3 Local, 4 Server.
    click_menu_item(cx, "tracks-filter", 1);
    assert!(engine.asked().iter().any(|query| {
        matches!(
            query,
            Query::Tracks {
                filter: TrackFilter::Liked,
                offset: 0,
                ..
            }
        )
    }));

    click_menu_item(cx, "tracks-filter", 4);
    assert!(engine.asked().iter().any(|query| {
        matches!(
            query,
            Query::Tracks {
                filter: TrackFilter::Source(SourceId(2)),
                offset: 0,
                ..
            }
        )
    }));
}

#[gpui_kit::test]
fn album_list_retries_a_failed_first_page(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 1,
        albums: 1,
        ..Default::default()
    });
    engine.set_settings(with_albums_pref(json!({ "layout": "list" })));
    let sort = AlbumSort::default();
    engine.refuse(
        Query::Albums {
            filter: AlbumFilter::All,
            sort,
            offset: 0,
            limit: 200,
        },
        au_contracts::error::CoreError::new(au_contracts::error::ErrorCode::Offline, "offline"),
    );
    let (_, cx) = open(cx, engine.clone(), route(RouteKind::Albums));
    frame(cx);
    assert!(contains_text(&tree_nodes(cx), t!("discover.load-failed").as_ref()));
    answer_albums(
        &engine,
        AlbumFilter::All,
        sort,
        vec![make_album(1, "Available again", None, None, 1)],
    );
    cx.update(|window, cx| window.click("albums-retry", cx));
    frame(cx);
    frame(cx);
    assert!(contains_text(&tree_nodes(cx), "Available again"));
}

#[gpui_kit::test]
fn albums_list_titles_adjust_selection_and_reduce_multi(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(LibrarySlice {
        tracks: 12,
        albums: 3,
        artists: 3,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    engine.set_settings(with_albums_pref(json!({ "layout": "list" })));
    answer_albums(
        &engine,
        AlbumFilter::All,
        AlbumSort::default(),
        vec![
            make_album(1, "Alpha", Some((1, "Mira")), Some(2020), 4),
            make_album(2, "Bravo", Some((2, "Juno")), Some(2021), 4),
            make_album(3, "Charlie", Some((3, "Ada")), Some(2022), 4),
        ],
    );

    let (ui, cx) = open(cx, engine, route(RouteKind::Albums));
    let selected =
        |cx: &mut VisualTestContext, i: usize| cx.update(|w, _| w.find(("album-list-row", i)).selected()) == Some(true);
    let secondary = cx.update(|_, cx| Modifiers::secondary_key(cx));
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };

    cx.update(|w, c| w.click_with_modifiers(("album-list-row", 0usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));

    cx.update(|w, c| w.click_with_modifiers(("album-list-row", 2usize), shift, c));
    frame(cx);
    assert!(selected(cx, 0) && selected(cx, 1) && selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));

    cx.update(|w, c| w.click_with_modifiers(("album-list-row", 1usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));

    // Plain-clicking an already-selected cover during multi-selection narrows to that row.
    cx.update(|w, c| w.click(("album-list-cover", 0usize), c));
    frame(cx);
    assert!(selected(cx, 0) && !selected(cx, 1) && !selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));

    cx.update(|w, c| w.click_with_modifiers(("album-list-row", 2usize), secondary, c));
    frame(cx);
    assert!(selected(cx, 0) && selected(cx, 2));

    // Plain-clicking an already-selected row/title during multi-selection narrows to that row.
    cx.update(|w, c| w.click(("album-list-row", 2usize), c));
    frame(cx);
    assert!(!selected(cx, 0) && selected(cx, 2));
    assert_eq!(cx.read(|cx| ui.nav.current(cx)), route(RouteKind::Albums));

    // Unmodified row/title click outside multi-selection opens directly.
    cx.update(|w, c| w.click(("album-list-row", 0usize), c));
    frame(cx);
    assert_eq!(
        cx.read(|cx| ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(1),
            text: None,
        }
    );
}
