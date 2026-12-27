//! Page navigation through library routes with a fake engine.
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    AlbumFilter, AlbumPage, AlbumSort, Intent, LibrarySlice, PlayTarget, Query, QueryResult, QueueIntent, SettingKey,
    SettingsSlice, Start, TrackPage,
};
use au_contracts::ids::{AlbumId, PlaylistId, TrackId};
use au_contracts::model::{Album, Playlist, PlaylistKind, SyncState, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext};

fn render(cx: &mut VisualTestContext) {
    for _ in 0..2 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }
}

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>, route: Route) -> &mut VisualTestContext {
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
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = Registry::open(route, &ui, window, cx);
        Root::new(view, window, cx)
    });
    cx.simulate_resize(DESKTOP);
    render(cx);
    cx
}

fn answer_albums(engine: &FakeEngine, total: u32) {
    for offset in [0, 1000] {
        engine.answer(
            Query::Albums {
                filter: AlbumFilter::All,
                sort: AlbumSort::default(),
                offset,
                limit: 200,
            },
            QueryResult::Albums(AlbumPage {
                total,
                offset,
                items: (offset..(offset + 200).min(total))
                    .map(|i| Album {
                        id: AlbumId(i64::from(i) + 1),
                        title: format!("Album {i}"),
                        artist: None,
                        year: None,
                        cover: None,
                        track_count: 1,
                        duration_ms: 0,
                        compilation: true,
                        added_at: 0,
                    })
                    .collect(),
            }),
        );
    }
}

#[gpui_kit::test]
fn compact_albums_clamp_when_the_last_page_disappears(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_settings(SettingsSlice {
        values: Arc::new(
            [(
                SettingKey::Ui("albums-view".to_owned()),
                serde_json::json!({"layout": "list"}),
            )]
            .into(),
        ),
        logins: Vec::new(),
    });
    engine.set_library(LibrarySlice {
        revision: 1,
        tracks: 1001,
        albums: 1001,
        ..Default::default()
    });
    answer_albums(&engine, 1001);
    let cx = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Albums,
            id: None,
            text: None,
        },
    );
    cx.update(|window, cx| window.click("pagination-next", cx));
    render(cx);
    cx.update(|window, _| {
        assert!(window.try_find(("album-list-row", 1000usize)).is_some());
        assert!(window.try_find(("album-list-row", 0usize)).is_none());
    });
    answer_albums(&engine, 1000);
    engine.set_library(LibrarySlice {
        revision: 2,
        tracks: 1000,
        albums: 1000,
        ..Default::default()
    });
    render(cx);
    cx.update(|window, _| {
        assert!(window.try_find(("album-list-row", 0usize)).is_some());
        assert!(window.try_find("pagination-next").is_none());
    });
}

#[gpui_kit::test]
fn playlist_page_uses_absolute_positions_even_for_repeated_songs(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let id = PlaylistId(1);
    let song = Track {
        id: TrackId(42),
        title: "Repeat".to_owned(),
        artists: vec![],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: vec![],
        duration_ms: 1000,
        cover: None,
        versions: vec![],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    };
    engine.answer(
        Query::Playlists,
        QueryResult::Playlists(vec![Playlist {
            id,
            name: "Long playlist".to_owned(),
            kind: PlaylistKind::Manual,
            track_count: 1001,
            duration_ms: 1_001_000,
            cover: None,
            source: None,
            sync: SyncState::LocalOnly,
            updated_at: 0,
            rules: None,
        }]),
    );
    for offset in [0, 1000] {
        engine.answer(
            Query::PlaylistItems { id, offset, limit: 200 },
            QueryResult::Tracks(TrackPage {
                items: vec![song.clone(); (1001 - offset as usize).min(200)],
                offset,
                total: 1001,
            }),
        );
    }
    let cx = open(
        cx,
        engine.clone(),
        Route {
            kind: RouteKind::Playlist,
            id: Some(id.0),
            text: None,
        },
    );
    cx.update(|window, cx| window.click("pagination-next", cx));
    render(cx);
    cx.update(|window, cx| window.click(("playlist-row", 1000usize), cx));
    cx.simulate_keystrokes("enter");
    render(cx);
    assert!(engine.intents().contains(&Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Playlist(id),
        start: Start::Place { index: 1000 },
        shuffle: None,
    })));
    assert!(
        !engine
            .asked()
            .iter()
            .any(|query| matches!(query, Query::PlaylistItems { offset: 1..=999, .. }))
    );
}
