//! Lists of songs, covers, grids and menus, used the way a screen uses them.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use au_contracts::audio::PcmTap;
use au_contracts::engine::{
    AlbumFilter, AlbumPage, AlbumSort, DownloadIntent, EngineApi, Intent, LibraryIntent, Notice, PlayStatus,
    PlayTarget, PlaybackSlice, PlaylistIntent, Quality, Query, QueryResult, QueueIntent, Slices, SourceState,
    SourceStatus, SourcesSlice, Start, TrackFilter, TrackPage, TrackSort, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, ArtistId, CoverId, PlaylistId, SourceId, TrackId};
use au_contracts::model::{Album, AlbumRef, ArtistRef, Playlist, PlaylistKind, SyncState, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::rt::BoxFut;
use au_contracts::theme::ThemeMode;
use au_contracts::widget::WidgetFrame;
use au_testkit::FakeEngine;
use au_ui_kit::controls::ContextMenuExt;
use au_ui_kit::grid::{AlbumSource, CoverGrid};
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::track_list::{Column, TrackList, TrackSource, playlist_menu_label, track_menu};
use au_ui_kit::{Nav, UiCx, home, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::{ClickOptions, TestWindowExt};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, Modifiers, ParentElement, Render, Styled,
    TestAppContext, TestSupportExt, VisualTestContext, Window, div, px,
};
use tokio::sync::{oneshot, watch};

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

fn open<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let mut view = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let built = build(window, cx);
        view = Some(built.clone());
        Root::new(built, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    frame(cx);
    (view.expect("the window has a view"), cx)
}

fn key(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    frame(cx);
}

fn track(i: usize) -> Track {
    Track {
        id: TrackId(i as i64 + 1),
        title: format!("Track {i}"),
        artists: vec![ArtistRef {
            id: ArtistId(500 + (i % 10) as i64),
            name: format!("Artist {}", i % 10),
        }],
        album: Some(AlbumRef {
            id: AlbumId(100 + (i % 10) as i64),
            title: format!("Album {}", i % 10),
        }),
        disc_no: Some(1),
        track_no: Some((i % 12 + 1) as u16),
        year: Some(2020),
        genres: vec!["Ambient".to_owned()],
        duration_ms: 180_000 + (i as u32 % 60) * 1000,
        cover: None,
        versions: Vec::new(),
        state: TrackState {
            liked: i.is_multiple_of(3),
            rating: Some((i % 5 + 1) as u8),
            play_count: (i % 17) as u32,
            skip_count: 0,
            last_played_at: None,
            added_at: 1_700_000_000_000 + i as i64 * 60_000,
        },
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn with_cover(mut track: Track, cover: i64) -> Track {
    track.cover = Some(CoverId(cover));
    track
}

fn prepare_pages(engine: &FakeEngine, total: usize, filter: TrackFilter) {
    let sort = TrackSort::default();
    let pages = total.div_ceil(200).max(1) as u32;
    for page in 0..pages {
        let offset = page * 200;
        let end = ((offset as usize) + 200).min(total);
        let items = (offset as usize..end).map(track).collect();
        engine.answer(
            Query::Tracks {
                filter: filter.clone(),
                sort,
                offset,
                limit: 200,
            },
            QueryResult::Tracks(TrackPage {
                items,
                total: total as u32,
                offset,
            }),
        );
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
        updated_at: 1_700_000_000_000,
        rules: None,
    }
}

fn album(i: usize) -> Album {
    Album {
        id: AlbumId(200 + i as i64),
        title: format!("Album {i}"),
        artist: Some(ArtistRef {
            id: ArtistId(300 + (i % 5) as i64),
            name: format!("Artist {}", i % 5),
        }),
        year: Some(2020 + (i % 5) as u16),
        cover: None,
        track_count: 10,
        duration_ms: 1_800_000,
        compilation: false,
        added_at: 1_700_000_000_000,
    }
}

fn track_query_count(engine: &FakeEngine) -> usize {
    engine
        .asked()
        .iter()
        .filter(|query| matches!(query, Query::Tracks { .. }))
        .count()
}

struct TracksView {
    ui: UiCx,
    filter: TrackFilter,
}

impl Render for TracksView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(TrackList::new(
            TrackSource::new("tracks", self.filter.clone()),
            vec![Column::Number, Column::Title, Column::Artist, Column::Duration],
            &self.ui,
        ))
    }
}

fn open_tracks(cx: &mut TestAppContext, engine: Arc<dyn EngineApi>) -> (Entity<TracksView>, &mut VisualTestContext) {
    open(cx, move |_, cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        cx.new(|_| TracksView {
            ui,
            filter: TrackFilter::All,
        })
    })
}

fn click_row(cx: &mut VisualTestContext, row: usize, modifiers: Modifiers) {
    cx.update(|window, cx| window.click_with_modifiers(("track-row", row), modifiers, cx));
    frame(cx);
}

fn row_selected(cx: &mut VisualTestContext, row: usize) -> Option<bool> {
    cx.update(|window, _| {
        window
            .try_find(("track-row", row))
            .and_then(|snapshot| snapshot.selected())
    })
}

fn row_label(cx: &mut VisualTestContext, row: usize) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(("track-row", row))
            .and_then(|snapshot| snapshot.label().map(str::to_owned))
    })
}

fn has_playing_row(cx: &mut VisualTestContext, row: usize) -> bool {
    cx.update(|window, _| window.try_find(("playing-row", row)).is_some())
}

fn open_row_menu(cx: &mut VisualTestContext, row: usize) {
    cx.update(|window, cx| window.right_click(("track-row", row), cx));
    frame(cx);
    frame(cx);
}

fn choose_row_menu(cx: &mut VisualTestContext, row: usize, downs: usize, submenu: bool) {
    open_row_menu(cx, row);
    let keys = "down ".repeat(downs);
    key(cx, keys.trim_end());
    if submenu {
        key(cx, "right");
        key(cx, "enter");
    } else {
        key(cx, "enter");
    }
    frame(cx);
}

#[gpui_kit::test]
fn scrolls_50k_rows(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 50_000, TrackFilter::All);
    let api: Arc<dyn EngineApi> = engine.clone();
    let (_, cx) = open_tracks(cx, api);
    frame(cx);
    assert!(track_query_count(&engine) <= 2);
    cx.update(|window, cx| window.click("pagination-last", cx));
    frame(cx);
    click_row(cx, 49_000, Modifiers::default());
    key(cx, "end");
    assert!(
        track_query_count(&engine) <= 2,
        "only the first chunk of each visited page is needed before the view rests"
    );

    cx.executor().advance_clock(Duration::from_millis(60));
    frame(cx);
    let pages = track_query_count(&engine);
    assert!(pages <= 3, "jumping to the end asked for {pages} pages");
    let label = row_label(cx, 49_999).expect("the last row is painted");
    assert!(label.contains("Track 49999"), "{label}");
}

#[gpui_kit::test]
fn replacing_the_filter_resets_the_page_even_with_the_same_table_name(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 1001, TrackFilter::All);
    prepare_pages(&engine, 1000, TrackFilter::Liked);
    let (view, cx) = open_tracks(cx, engine.clone());
    frame(cx);
    cx.update(|window, cx| window.click("pagination-next", cx));
    frame(cx);
    assert!(row_label(cx, 1000).is_some());
    view.update(cx, |view, cx| {
        view.filter = TrackFilter::Liked;
        cx.notify();
    });
    frame(cx);
    frame(cx);
    assert!(row_label(cx, 0).is_some());
    assert!(cx.update(|window, _| window.try_find("pagination-next").is_none()));
    assert!(engine.asked().iter().any(|query| matches!(
        query,
        Query::Tracks {
            filter: TrackFilter::Liked,
            offset: 0,
            limit: 200,
            ..
        }
    )));
}

#[gpui_kit::test]
fn later_song_pages_keep_absolute_order_and_clear_old_picks(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 1003, TrackFilter::All);
    let (_, cx) = open_tracks(cx, engine.clone());
    click_row(cx, 1, Modifiers::default());
    cx.update(|window, cx| window.click("pagination-next", cx));
    frame(cx);
    assert_eq!(row_selected(cx, 1001), Some(false));
    assert!(row_label(cx, 1000).is_some_and(|s| s.contains("Track 1000")));
    assert_eq!(row_label(cx, 1003), None);
    let play = |what, start| {
        Intent::Queue(QueueIntent::Play {
            what,
            start,
            shuffle: None,
        })
    };
    click_row(cx, 1002, Modifiers::default());
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&play(
            PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default()
            },
            Start::Song { id: TrackId(1003) },
        ))
    );
    click_row(
        cx,
        1000,
        Modifiers {
            control: true,
            ..Default::default()
        },
    );
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&play(
            PlayTarget::Tracks(vec![TrackId(1003), TrackId(1001)]),
            Start::First,
        ))
    );
    key(cx, "ctrl-a enter");
    assert_eq!(
        engine.intents().last(),
        Some(&play(
            PlayTarget::Tracks(vec![TrackId(1001), TrackId(1002), TrackId(1003)]),
            Start::First,
        ))
    );
    cx.update(|window, cx| window.click("pagination-previous", cx));
    frame(cx);
    assert_eq!(row_selected(cx, 1), Some(false));
}

#[gpui_kit::test]
fn selection_model(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 1000, TrackFilter::All);
    engine.answer(
        Query::Playlists,
        QueryResult::Playlists(vec![playlist(7, "Favourites")]),
    );
    let api: Arc<dyn EngineApi> = engine.clone();
    let (_, cx) = open_tracks(cx, api);

    click_row(cx, 2, Modifiers::default());
    assert_eq!(row_selected(cx, 2), Some(true));
    assert_eq!(row_selected(cx, 3), Some(false));

    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    click_row(cx, 4, ctrl);
    assert_eq!(row_selected(cx, 2), Some(true));
    assert_eq!(row_selected(cx, 4), Some(true));

    click_row(cx, 6, Modifiers::default());
    assert_eq!(row_selected(cx, 2), Some(false));
    assert_eq!(row_selected(cx, 6), Some(true));

    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    click_row(cx, 8, shift);
    for row in 6..=8 {
        assert_eq!(row_selected(cx, row), Some(true), "row {row}");
    }
    assert_eq!(row_selected(cx, 9), Some(false));

    key(cx, "down");
    assert_eq!(row_selected(cx, 9), Some(true));
    assert_eq!(row_selected(cx, 8), Some(false));
    key(cx, "up");
    assert_eq!(row_selected(cx, 8), Some(true));

    key(cx, "ctrl-a");
    assert_eq!(row_selected(cx, 0), Some(true));
    assert_eq!(row_selected(cx, 8), Some(true));
    let pages_before = track_query_count(&engine);
    choose_row_menu(cx, 2, 4, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default(),
            },
            on: true,
        }))
    );
    assert_eq!(
        track_query_count(&engine),
        pages_before,
        "selecting everything uses the target of the source"
    );

    key(cx, "escape");
    assert_eq!(row_selected(cx, 0), Some(false));

    click_row(cx, 10, Modifiers::default());
    key(cx, "shift-end");
    let before_action = track_query_count(&engine);
    open_row_menu(cx, 999);
    key(cx, "down down down down");
    key(cx, "enter");
    frame(cx);
    match engine.intents().last() {
        Some(Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(ids),
            on: true,
        })) => {
            assert_eq!(ids.len(), 990);
            assert_eq!(ids.first(), Some(&TrackId(11)));
            assert_eq!(ids.last(), Some(&TrackId(1000)));
        }
        other => panic!("expected SetLiked for the selected range, got {other:?}"),
    }
    assert!(
        track_query_count(&engine) > before_action,
        "the pages outside the view are read before the action"
    );
}

#[gpui_kit::test]
fn right_click_selects_before_opening_actions(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 8, TrackFilter::All);
    engine.answer(Query::Playlists, QueryResult::Playlists(Vec::new()));
    let (_, cx) = open_tracks(cx, engine.clone());
    click_row(cx, 0, Modifiers::default());
    open_row_menu(cx, 4);
    assert_eq!(row_selected(cx, 0), Some(false));
    assert_eq!(row_selected(cx, 4), Some(true));
    key(cx, "escape");

    let right = ClickOptions::new().with_button(gpui_kit::MouseButton::Right);
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    cx.update(|w, c| w.click_with_options(("track-row", 1usize), right.with_modifiers(ctrl), c));
    frame(cx);
    assert_eq!(row_selected(cx, 4), Some(true));
    assert_eq!(row_selected(cx, 1), Some(true));
    assert!(!engine.intents().iter().any(|intent| matches!(intent, Intent::Queue(_))));
    key(cx, "down down enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::PlayNext {
            what: PlayTarget::Tracks(vec![TrackId(5), TrackId(2)]),
        }))
    );

    open_row_menu(cx, 4);
    assert_eq!(row_selected(cx, 1), Some(true));
    key(cx, "escape");
    key(cx, "shift-f10");
    frame(cx);
    key(cx, "down down down enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Append {
            what: PlayTarget::Tracks(vec![TrackId(5), TrackId(2)]),
        }))
    );
    key(cx, "down");
    assert_eq!(row_selected(cx, 5), Some(true), "focus follows the right click");
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    cx.update(|w, c| w.click_with_options(("track-row", 3usize), right.with_modifiers(shift), c));
    frame(cx);
    for row in 3..=5 {
        assert_eq!(row_selected(cx, row), Some(true));
    }
    key(cx, "down down enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::PlayNext {
            what: PlayTarget::Tracks(vec![TrackId(6), TrackId(5), TrackId(4)]),
        }))
    );
}

#[gpui_kit::test]
fn ordered_selection_plays_from_the_first_pick(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 5, TrackFilter::All);
    engine.answer(Query::Playlists, QueryResult::Playlists(Vec::new()));
    let (_, cx) = open_tracks(cx, engine.clone());
    let ctrl = Modifiers {
        control: true,
        ..Modifiers::default()
    };
    click_row(cx, 4, Modifiers::default());
    click_row(cx, 1, ctrl);
    click_row(cx, 3, ctrl);
    click_row(cx, 1, ctrl);
    click_row(cx, 1, ctrl);
    let what = PlayTarget::Tracks(vec![TrackId(5), TrackId(4), TrackId(2)]);
    let play = Intent::Queue(QueueIntent::Play {
        what: what.clone(),
        start: Start::First,
        shuffle: None,
    });
    key(cx, "enter");
    assert_eq!(engine.intents().last(), Some(&play));

    choose_row_menu(cx, 3, 2, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::PlayNext { what }))
    );
    choose_row_menu(cx, 1, 1, false);
    assert_eq!(engine.intents().last(), Some(&play));

    let before = engine.intents().len();
    cx.update(|window, cx| window.double_click(("track-row", 3usize), cx));
    frame(cx);
    assert_eq!(&engine.intents()[before..], &[play]);
    assert_eq!(row_selected(cx, 4), Some(true));

    click_row(cx, 2, Modifiers::default());
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default()
            },
            start: Start::Song { id: TrackId(3) },
            shuffle: None,
        }))
    );
}

#[gpui_kit::test]
fn keyboard_selection_distinguishes_a_reverse_range_from_select_all(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 4, TrackFilter::All);
    let (_, cx) = open_tracks(cx, engine.clone());
    click_row(cx, 3, Modifiers::default());
    key(cx, "shift-home");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(4), TrackId(3), TrackId(2), TrackId(1)]),
            start: Start::First,
            shuffle: None,
        }))
    );

    click_row(cx, 3, Modifiers::default());
    key(cx, "ctrl-up ctrl-up");
    assert_eq!(row_selected(cx, 1), Some(false));
    assert_eq!(row_selected(cx, 3), Some(true));
    key(cx, "ctrl-space");
    assert_eq!(row_selected(cx, 1), Some(true));
    key(cx, "ctrl-shift-up");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(4), TrackId(2), TrackId(1)]),
            start: Start::First,
            shuffle: None,
        }))
    );
    key(cx, "ctrl-a");
    let before = track_query_count(&engine);
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default()
            },
            start: Start::First,
            shuffle: None,
        }))
    );
    assert_eq!(track_query_count(&engine), before);
}

#[gpui_kit::test]
fn range_order_starts_at_the_keyboard_cursor_after_a_jump(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 10, TrackFilter::All);
    let (_, cx) = open_tracks(cx, engine.clone());
    click_row(cx, 9, Modifiers::default());
    key(cx, "ctrl-home ctrl-shift-down enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(10), TrackId(1), TrackId(2)]),
            start: Start::First,
            shuffle: None,
        }))
    );
}

#[gpui_kit::test]
fn keyboard_picks_keep_their_positions_across_pages(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 1000, TrackFilter::All);
    let (_, cx) = open_tracks(cx, engine.clone());
    click_row(cx, 3, Modifiers::default());
    key(cx, "ctrl-end ctrl-space");
    key(cx, "ctrl-home ctrl-space");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(4), TrackId(1000), TrackId(1)]),
            start: Start::First,
            shuffle: None,
        }))
    );
}

#[gpui_kit::test]
fn selection_never_submits_a_partial_list(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 1600, TrackFilter::All);
    engine.answer(Query::Playlists, QueryResult::Playlists(Vec::new()));
    let (_, cx) = open_tracks(cx, engine.clone());
    click_row(cx, 10, Modifiers::default());
    key(cx, "shift-end");
    let middle = Query::Tracks {
        filter: TrackFilter::All,
        sort: TrackSort::default(),
        offset: 400,
        limit: 200,
    };
    engine.answer(
        middle.clone(),
        QueryResult::Tracks(TrackPage {
            items: vec![track(400)],
            offset: 400,
            total: 1600,
        }),
    );
    let before = engine.asked().len();
    key(cx, "enter");
    assert!(engine.asked()[before..].contains(&middle));
    assert!(
        !engine
            .intents()
            .iter()
            .any(|i| matches!(i, Intent::Queue(QueueIntent::Play { .. })))
    );
    let before = engine.asked().len();
    choose_row_menu(cx, 999, 4, false);
    assert!(engine.asked()[before..].contains(&middle));
    assert!(
        !engine
            .intents()
            .iter()
            .any(|i| matches!(i, Intent::Library(LibraryIntent::SetLiked { .. })))
    );
}

#[gpui_kit::test]
fn menu_dispatches_right_intents(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 30, TrackFilter::All);
    engine.answer(
        Query::Playlists,
        QueryResult::Playlists(vec![playlist(7, "Favourites")]),
    );
    let api: Arc<dyn EngineApi> = engine.clone();
    let (view, cx) = open_tracks(cx, api);

    choose_row_menu(cx, 1, 1, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(2)]),
            start: Start::Song { id: TrackId(2) },
            shuffle: None,
        }))
    );

    choose_row_menu(cx, 1, 2, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::PlayNext {
            what: PlayTarget::Tracks(vec![TrackId(2)]),
        }))
    );

    choose_row_menu(cx, 1, 3, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Append {
            what: PlayTarget::Tracks(vec![TrackId(2)]),
        }))
    );

    choose_row_menu(cx, 1, 4, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![TrackId(2)]),
            on: true,
        }))
    );

    // Skip "New playlist…" (first submenu entry) to select "Favourites · Local".
    open_row_menu(cx, 1);
    key(cx, "down down down down down");
    key(cx, "right");
    key(cx, "down");
    key(cx, "enter");
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::Add {
            id: PlaylistId(7),
            what: PlayTarget::Tracks(vec![TrackId(2)]),
        }))
    );

    choose_row_menu(cx, 1, 6, false);
    assert_eq!(
        cx.read(|cx| view.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(101),
            text: None,
        }
    );

    choose_row_menu(cx, 1, 7, false);
    assert_eq!(
        cx.read(|cx| view.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Artist,
            id: Some(501),
            text: None,
        }
    );

    choose_row_menu(cx, 1, 8, false);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Download(DownloadIntent::Add {
            what: PlayTarget::Tracks(vec![TrackId(2)]),
            quality: Quality::Original,
        }))
    );
}

struct MenuHost {
    ui: UiCx,
    ids: Vec<TrackId>,
}

impl Render for MenuHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = self.ui.clone();
        let ids = self.ids.clone();
        div().size_full().child(
            div()
                .id("menu-trigger")
                .size(px(80.0))
                .test_support()
                .child("menu")
                .context_menu(move |menu, window, cx| track_menu(ids.clone(), &ui).apply(menu, window, cx)),
        )
    }
}

#[gpui_kit::test]
fn standalone_track_menu_asks_for_the_track(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let ids = vec![TrackId(1), TrackId(2)];
    engine.answer(
        Query::TracksByIds { ids: ids.clone() },
        QueryResult::Tracks(TrackPage {
            items: vec![track(0)],
            total: 1,
            offset: 0,
        }),
    );
    engine.answer(Query::Playlists, QueryResult::Playlists(vec![playlist(9, "Road trip")]));
    let api: Arc<dyn EngineApi> = engine.clone();
    let (view, cx) = open(cx, move |_, cx| {
        let ui = UiCx {
            engine: api,
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        cx.new(|_| MenuHost { ui, ids })
    });

    cx.update(|window, cx| window.right_click("menu-trigger", cx));
    frame(cx);
    frame(cx);
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(1), TrackId(2)]),
            start: Start::Song { id: TrackId(1) },
            shuffle: None,
        }))
    );

    cx.update(|window, cx| window.right_click("menu-trigger", cx));
    frame(cx);
    frame(cx);
    key(cx, "down down down down down");
    key(cx, "right");
    key(cx, "down");
    key(cx, "enter");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::Add {
            id: PlaylistId(9),
            what: PlayTarget::Tracks(vec![TrackId(1), TrackId(2)]),
        }))
    );

    cx.update(|window, cx| window.right_click("menu-trigger", cx));
    frame(cx);
    frame(cx);
    key(cx, "down down down down down down");
    key(cx, "enter");
    assert_eq!(
        cx.read(|cx| view.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(100),
            text: None,
        }
    );
}

fn source_status(id: i64, name: &str, kind: SourceKind, enabled: bool, caps: Capabilities) -> SourceStatus {
    SourceStatus {
        config: SourceConfig {
            id: SourceId(id),
            kind,
            name: name.to_owned(),
            enabled,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::Value::Null,
        },
        state: SourceState::Idle,
        tracks: 0,
        last_sync_at: None,
        capabilities: caps,
    }
}

#[gpui_kit::test]
fn playlist_menu_labels_and_create_dialog(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_sources(SourcesSlice {
        sources: vec![
            source_status(
                1,
                "Local folder",
                SourceKind::Local,
                true,
                Capabilities::PLAYLISTS_WRITE,
            ),
            source_status(
                9,
                "Navidrome",
                SourceKind::Subsonic,
                true,
                Capabilities::PLAYLISTS_WRITE,
            ),
            source_status(
                10,
                "Read only",
                SourceKind::Jellyfin,
                true,
                Capabilities::PLAYLISTS_READ,
            ),
            source_status(
                11,
                "Disabled",
                SourceKind::Subsonic,
                false,
                Capabilities::PLAYLISTS_WRITE,
            ),
        ],
        ..SourcesSlice::default()
    });
    let ids = vec![TrackId(1), TrackId(2)];
    engine.answer(
        Query::TracksByIds { ids: ids.clone() },
        QueryResult::Tracks(TrackPage {
            items: vec![track(0)],
            total: 1,
            offset: 0,
        }),
    );
    let mut remote_playlist = playlist(12, "Road trip");
    remote_playlist.source = Some(SourceId(9));
    engine.answer(
        Query::Playlists,
        QueryResult::Playlists(vec![playlist(7, "Favourites"), remote_playlist.clone()]),
    );
    let api: Arc<dyn EngineApi> = engine.clone();
    let (view, cx) = open(cx, move |_, cx| {
        let ui = UiCx {
            engine: api,
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        cx.new(|_| MenuHost { ui, ids })
    });

    let (local_label, remote_label) = cx.read(|cx| {
        let ui = &view.read(cx).ui;
        (
            playlist_menu_label(&playlist(7, "Favourites"), ui),
            playlist_menu_label(&remote_playlist, ui),
        )
    });
    assert_eq!(local_label.as_ref(), "Favourites · Local");
    assert_eq!(remote_label.as_ref(), "Road trip · Navidrome");

    cx.update(|window, cx| window.right_click("menu-trigger", cx));
    frame(cx);
    frame(cx);
    key(cx, "down down down down down");
    key(cx, "right");
    key(cx, "enter");
    assert!(cx.update(|window, _| window.try_find("create-playlist-dialog").is_some()));
    assert!(cx.update(|window, _| window.try_find(("create-playlist-source", 0usize)).is_some()));
    assert!(cx.update(|window, _| window.try_find(("create-playlist-source", 1usize)).is_some()));
    assert!(cx.update(|window, _| window.try_find(("create-playlist-source", 2usize)).is_none()));

    cx.simulate_input("Late Night");
    frame(cx);
    cx.update(|window, cx| window.click(("create-playlist-source", 1usize), cx));
    frame(cx);
    cx.update(|window, cx| window.click("create-playlist-submit", cx));
    frame(cx);
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::Create {
            name: "Late Night".to_owned(),
            what: Some(PlayTarget::Tracks(vec![TrackId(1), TrackId(2)])),
            source: Some(SourceId(9)),
        }))
    );
    assert!(cx.update(|window, _| window.try_find("create-playlist-dialog").is_none()));
}

#[gpui_kit::test]
fn playing_row_is_marked(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    prepare_pages(&engine, 100, TrackFilter::All);
    let api: Arc<dyn EngineApi> = engine.clone();
    let (_, cx) = open_tracks(cx, api);
    let pages = track_query_count(&engine);

    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        track: Some(track(3)),
        ..PlaybackSlice::default()
    });
    frame(cx);
    frame(cx);
    assert!(has_playing_row(cx, 3));
    assert!(!has_playing_row(cx, 4));

    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        track: Some(track(5)),
        ..PlaybackSlice::default()
    });
    frame(cx);
    frame(cx);
    assert!(!has_playing_row(cx, 3));
    assert!(has_playing_row(cx, 5));
    assert_eq!(
        track_query_count(&engine),
        pages,
        "a new song does not read the pages again"
    );
}

struct CancelGuard {
    cancelled: Arc<Mutex<Vec<CoverId>>>,
    id: CoverId,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        if let Ok(mut list) = self.cancelled.lock() {
            list.push(self.id);
        }
    }
}

struct ProbeEngine {
    inner: Arc<FakeEngine>,
    pending: Mutex<Vec<oneshot::Sender<Result<QueryResult, CoreError>>>>,
    cancelled: Arc<Mutex<Vec<CoverId>>>,
}

impl ProbeEngine {
    fn new(inner: Arc<FakeEngine>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            pending: Mutex::new(Vec::new()),
            cancelled: Arc::new(Mutex::new(Vec::new())),
        })
    }

    fn waiting(&self) -> usize {
        match self.pending.lock() {
            Ok(list) => list.len(),
            Err(_) => 0,
        }
    }

    fn cancelled_ids(&self) -> Vec<CoverId> {
        match self.cancelled.lock() {
            Ok(list) => list.clone(),
            Err(_) => Vec::new(),
        }
    }
}

impl EngineApi for ProbeEngine {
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
        match query {
            Query::Cover { id, .. } => {
                let (tell, wait) = oneshot::channel();
                if let Ok(mut pending) = self.pending.lock() {
                    pending.push(tell);
                }
                let guard = CancelGuard {
                    cancelled: self.cancelled.clone(),
                    id,
                };
                Box::pin(async move {
                    let _guard = guard;
                    match wait.await {
                        Ok(answer) => answer,
                        Err(_) => Err(CoreError::new(ErrorCode::Unsupported, "the cover query was dropped")),
                    }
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
fn cover_cancels_when_scrolled_away(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let items: Vec<Track> = (0..50).map(|i| with_cover(track(i), 1000 + i as i64)).collect();
    engine.answer(
        Query::Tracks {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
            offset: 0,
            limit: 200,
        },
        QueryResult::Tracks(TrackPage {
            items,
            total: 50,
            offset: 0,
        }),
    );
    let probe = ProbeEngine::new(engine);
    let api: Arc<dyn EngineApi> = probe.clone();
    let (_, cx) = open_tracks(cx, api);
    frame(cx);
    assert!(probe.waiting() > 0, "the covers of the visible rows are asked for");
    assert!(!probe.cancelled_ids().contains(&CoverId(1000)));
    let pending = probe.waiting();
    frame(cx);
    assert_eq!(probe.waiting(), pending, "redrawing keeps pending cover requests");

    click_row(cx, 0, Modifiers::default());
    key(cx, "end");
    frame(cx);
    frame(cx);
    assert!(
        probe.cancelled_ids().contains(&CoverId(1000)),
        "scrolling the first row away cancels its cover query"
    );
}

struct GridView {
    ui: UiCx,
}

impl Render for GridView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(CoverGrid::new(AlbumSource::new(AlbumFilter::All), &self.ui))
    }
}

fn tile_selected(cx: &mut VisualTestContext, index: usize) -> Option<bool> {
    cx.update(|window, _| {
        window
            .try_find(("grid-tile", index))
            .and_then(|snapshot| snapshot.selected())
    })
}

#[gpui_kit::test]
fn cover_pages_start_on_a_new_grid_row_and_open_absolute_indices(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    for offset in [0, 1000] {
        engine.answer(
            Query::Albums {
                filter: AlbumFilter::All,
                sort: AlbumSort::default(),
                offset,
                limit: 200,
            },
            QueryResult::Albums(AlbumPage {
                items: (offset..(offset + 200).min(1002)).map(|i| album(i as usize)).collect(),
                total: 1002,
                offset,
            }),
        );
    }
    let (view, cx) = open(cx, move |_, cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        cx.new(|_| GridView { ui })
    });
    frame(cx);
    cx.update(|window, cx| window.click("pagination-next", cx));
    frame(cx);
    assert_eq!(tile_selected(cx, 1000), Some(false));
    assert_eq!(tile_selected(cx, 1002), None);
    cx.update(|window, cx| window.click(("grid-tile", 1000usize), cx));
    key(cx, "end enter");
    assert_eq!(cx.read(|cx| view.read(cx).ui.nav.current(cx).id), Some(1201));
}

#[gpui_kit::test]
fn grid_moves_and_opens_on_enter(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let albums: Vec<Album> = (0..30).map(album).collect();
    engine.answer(
        Query::Albums {
            filter: AlbumFilter::All,
            sort: AlbumSort::default(),
            offset: 0,
            limit: 200,
        },
        QueryResult::Albums(AlbumPage {
            items: albums,
            total: 30,
            offset: 0,
        }),
    );
    let api: Arc<dyn EngineApi> = engine.clone();
    let (view, cx) = open(cx, move |_, cx| {
        let ui = UiCx {
            engine: api,
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        cx.new(|_| GridView { ui })
    });
    frame(cx);
    assert_eq!(tile_selected(cx, 0), Some(false));
    assert!(cx.update(|w, _| w.try_find(("grid-check", 0usize)).is_none()));

    cx.update(|window, cx| window.click(("grid-tile", 0usize), cx));
    frame(cx);
    assert_eq!(tile_selected(cx, 0), Some(true));
    cx.update(|window, _| {
        for index in 0..=1usize {
            let cover = window.find(("grid-art", index)).bounds();
            let check = window.find(("grid-check", index)).bounds();
            assert!(check.is_contained_within(&cover));
            assert!(check.right() < cover.center().x && check.top() > cover.center().y);
        }
    });

    key(cx, "end");
    assert_eq!(tile_selected(cx, 29), Some(true));
    key(cx, "home");
    assert_eq!(tile_selected(cx, 0), Some(true));

    key(cx, "right");
    assert_eq!(tile_selected(cx, 1), Some(true));
    assert_eq!(tile_selected(cx, 0), Some(false));

    // At 1280 px with 180 px tiles and 16 px gaps, six columns fit.
    key(cx, "down");
    assert_eq!(tile_selected(cx, 7), Some(true));

    key(cx, "enter");
    assert_eq!(
        cx.read(|cx| view.read(cx).ui.nav.current(cx)),
        Route {
            kind: RouteKind::Album,
            id: Some(207),
            text: None,
        }
    );
}

#[test]
fn lists_in_dark_and_light() {
    for (name, mode) in [("dark", ThemeMode::Dark), ("light", ThemeMode::Light)] {
        shot(&format!("lists/tracks-{name}"), DESKTOP, mode, |_window, cx| {
            let engine = FakeEngine::new();
            prepare_pages(&engine, 200, TrackFilter::All);
            let api: Arc<dyn EngineApi> = engine;
            let ui = UiCx {
                engine: api,
                nav: Nav::new(home(), cx),
            };
            ui.share(cx);
            cx.new(|_| TracksView {
                ui,
                filter: TrackFilter::All,
            })
            .into()
        });
    }
}

#[test]
fn albums_in_dark() {
    au_ui_kit::testing::shot_after(
        "lists/albums-dark",
        DESKTOP,
        ThemeMode::Dark,
        |_window, cx| {
            let engine = FakeEngine::new();
            let albums: Vec<Album> = (0..24).map(album).collect();
            engine.answer(
                Query::Albums {
                    filter: AlbumFilter::All,
                    sort: AlbumSort::default(),
                    offset: 0,
                    limit: 200,
                },
                QueryResult::Albums(AlbumPage {
                    items: albums,
                    total: 24,
                    offset: 0,
                }),
            );
            let api: Arc<dyn EngineApi> = engine;
            let ui = UiCx {
                engine: api,
                nav: Nav::new(home(), cx),
            };
            ui.share(cx);
            cx.new(|_| GridView { ui }).into()
        },
        |window, cx| {
            window.click(("grid-tile", 1usize), cx);
            window.draw(cx).clear(cx);
            window.click(("grid-check", 3usize), cx);
        },
    );
}

#[gpui_kit::test]
fn a_failed_grid_refresh_cannot_select_the_previous_page(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let query = Query::Albums {
        filter: AlbumFilter::All,
        sort: AlbumSort::default(),
        offset: 0,
        limit: 200,
    };
    engine.answer(
        query.clone(),
        QueryResult::Albums(AlbumPage {
            items: vec![album(0), album(1)],
            total: 2,
            offset: 0,
        }),
    );
    let api: Arc<dyn EngineApi> = engine.clone();
    let (_, cx) = open(cx, move |_, cx| {
        let ui = UiCx {
            engine: api,
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        cx.new(|_| GridView { ui })
    });
    frame(cx);
    cx.update(|w, c| w.click(("grid-tile", 0usize), c));
    frame(cx);
    assert_eq!(tile_selected(cx, 0), Some(true));
    engine.refuse(
        query,
        au_contracts::error::CoreError::new(au_contracts::error::ErrorCode::NotFound, "stale"),
    );
    engine.set_library(au_contracts::engine::LibrarySlice {
        revision: 1,
        ..Default::default()
    });
    frame(cx);
    assert_eq!(tile_selected(cx, 0), None);
}
