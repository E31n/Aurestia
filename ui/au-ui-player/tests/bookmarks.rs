//! Bookmarks page, driven with the fake engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    Bookmark, Intent, LibraryIntent, LibrarySlice, PlayStatus, PlayTarget, PlaybackIntent, PlaybackSlice, Query,
    QueryResult, QueueIntent, Start, TrackPage,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, BookmarkId, TrackId};
use au_contracts::model::{ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{ElementId, TestAppContext, VisualTestContext};
use serde_json::Value;

fn route() -> Route {
    Route {
        kind: RouteKind::Bookmarks,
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

fn open(cx: &mut TestAppContext, engine: Arc<FakeEngine>) -> (UiCx, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        set_theme(&theme(ThemeMode::Dark), cx);
    });
    let ui = cx.update(|cx| {
        let ui = UiCx {
            engine,
            nav: Nav::new(route(), cx),
        };
        ui.share(cx);
        ui
    });
    let mut registry = Registry::default();
    au_ui_player::register(&mut registry);
    cx.update(|cx| registry.install(cx));
    let open_ui = ui.clone();
    let (_, vcx) = cx.add_window_view(move |window, cx| {
        let view = Registry::open(route(), &open_ui, window, cx);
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

fn library(revision: u64) -> LibrarySlice {
    LibrarySlice {
        tracks: 8,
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
        duration_ms: 240_000,
        cover: None,
        versions: Vec::new(),
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn playback(track: Option<Track>, play: u64, position_ms: u32) -> PlaybackSlice {
    PlaybackSlice {
        status: PlayStatus::Paused,
        play,
        track,
        position_ms,
        at_mono_ms: 0,
        duration_ms: 240_000,
        ..PlaybackSlice::default()
    }
}

fn mark(id: i64, track: TrackId, start_ms: u32, end_ms: Option<u32>, label: &str, note: &str) -> Bookmark {
    Bookmark {
        id: BookmarkId(id),
        track,
        start_ms,
        end_ms,
        label: label.to_owned(),
        note: note.to_owned(),
        created_at: 0,
    }
}

fn answer_bookmarks(engine: &FakeEngine, track: Option<TrackId>, marks: Vec<Bookmark>) {
    engine.answer(Query::Bookmarks { track }, QueryResult::Bookmarks(marks));
}

fn answer_tracks(engine: &FakeEngine, ids: &[TrackId], tracks: &[Track]) {
    engine.answer(
        Query::TracksByIds { ids: ids.to_vec() },
        QueryResult::Tracks(TrackPage {
            items: tracks.to_vec(),
            total: tracks.len() as u32,
            offset: 0,
        }),
    );
}

#[gpui_kit::test]
fn a_large_collection_only_draws_visible_bookmarks(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let marks = (1..=500)
        .map(|id| mark(id, TrackId(1), id as u32 * 100, None, "Moment", ""))
        .collect();
    answer_bookmarks(&engine, None, marks);
    answer_tracks(&engine, &[TrackId(1)], &[track(1, "Alpha")]);
    let (_, view) = open(cx, engine);
    assert!(view.update(|window, _| window.try_find(("bookmark-row", 1usize)).is_some()));
    assert!(view.update(|window, _| window.try_find(("bookmark-row", 500usize)).is_none()));
}

#[gpui_kit::test]
fn bookmark_list_and_edit(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    let alpha = track(1, "Alpha");
    let bravo = track(2, "Bravo");
    engine.set_playback(playback(Some(alpha.clone()), 3, 62_000));
    let marks = vec![
        mark(10, TrackId(1), 12_000, None, "Verse", ""),
        mark(11, TrackId(2), 45_000, Some(60_000), "Chorus", "Big moment"),
    ];
    answer_bookmarks(&engine, None, marks.clone());
    answer_tracks(&engine, &[TrackId(1), TrackId(2)], &[alpha, bravo.clone()]);
    let (_, cx) = open(cx, engine.clone());
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("bookmarks.title").as_ref()));
    assert!(contains_text(&shown, t!("bookmarks.count", count = 2).as_ref()));
    assert!(contains_text(&shown, "Verse"));
    assert!(contains_text(&shown, "Chorus"));
    assert!(contains_text(&shown, "Alpha · 0:12"));
    assert!(contains_text(&shown, "Bravo · 0:45 – 1:00"));
    assert!(contains_text(&shown, "Big moment"));

    engine.refuse(
        Query::Bookmarks { track: None },
        CoreError::new(ErrorCode::Unsupported, "offline"),
    );
    engine.set_library(library(2));
    frame(cx);
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(
        contains_text(&shown, "Verse"),
        "old bookmarks stay while a reload fails"
    );

    click(cx, "bookmarks-add");
    frame(cx);
    assert!(contains_text(&tree_nodes(cx), t!("bookmarks.form-add-title").as_ref()));
    click(cx, "bookmark-note-input");
    cx.simulate_input("my note");
    frame(cx);
    click(cx, "bookmarks-form-save");
    frame(cx);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Library(LibraryIntent::AddBookmark {
            track: TrackId(1),
            start_ms: 62_000,
            end_ms: None,
            label: t!("bookmarks.default-label", time = "1:02".to_owned()).to_string(),
            note: "my note".to_owned(),
        }))
    );

    click(cx, ("bookmark-row", 10usize));
    frame(cx);
    assert!(
        matches!(
            engine.intents().last(),
            Some(Intent::Playback(PlaybackIntent::SeekTo { ms: 12_000, play: 3, sequence })) if *sequence > 0
        ),
        "jumping inside the playing song seeks at once: {:?}",
        engine.intents().last()
    );

    click(cx, ("bookmark-row", 11usize));
    frame(cx);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![TrackId(2)]),
            start: Start::First,
            shuffle: None,
        })),
        "a bookmark of another song starts that song first"
    );
    engine.set_playback(playback(Some(bravo), 4, 0));
    frame(cx);
    frame(cx);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Playback(PlaybackIntent::SeekTo {
            ms: 45_000,
            play: 4,
            sequence: 0,
        })),
        "once the other song starts, the bookmark is sought"
    );

    answer_bookmarks(&engine, Some(TrackId(2)), vec![marks[1].clone()]);
    answer_tracks(&engine, &[TrackId(2)], &[track(2, "Bravo")]);
    click(cx, "bookmarks-filter-current");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Chorus"));
    assert!(!contains_text(&shown, "Verse"), "only the playing song's bookmarks");
    answer_bookmarks(&engine, None, marks.clone());
    click(cx, "bookmarks-filter-all");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, "Verse"));
    assert!(contains_text(&shown, "Chorus"));

    click(cx, ("bookmark-edit", 10usize));
    frame(cx);
    assert!(contains_text(&tree_nodes(cx), t!("bookmarks.form-edit-title").as_ref()));
    click(cx, "bookmark-label-input");
    cx.simulate_keystrokes("ctrl-a");
    frame(cx);
    cx.simulate_input("new verse");
    frame(cx);
    click(cx, "bookmark-note-input");
    cx.simulate_input("quiet start");
    frame(cx);
    click(cx, "bookmarks-form-save");
    frame(cx);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Library(LibraryIntent::EditBookmark {
            id: BookmarkId(10),
            label: "new verse".to_owned(),
            note: "quiet start".to_owned(),
        }))
    );

    click(cx, ("bookmark-delete", 11usize));
    frame(cx);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Library(LibraryIntent::RemoveBookmark { id: BookmarkId(11) }))
    );
    let shown = tree_nodes(cx);
    assert!(!contains_text(&shown, "Big moment"), "deleted bookmark leaves the list");
    assert!(contains_text(
        &shown,
        t!("bookmarks.deleted", label = "Chorus".to_owned()).as_ref()
    ));
    click(cx, "bookmarks-undo");
    frame(cx);
    assert_eq!(
        engine.intents().last().cloned(),
        Some(Intent::Library(LibraryIntent::AddBookmark {
            track: TrackId(2),
            start_ms: 45_000,
            end_ms: Some(60_000),
            label: "Chorus".to_owned(),
            note: "Big moment".to_owned(),
        })),
        "undo puts the bookmark back"
    );
    assert!(!contains_text(
        &tree_nodes(cx),
        t!("bookmarks.deleted", label = "Chorus".to_owned()).as_ref()
    ));
}

#[gpui_kit::test]
fn empty_states(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    answer_bookmarks(&engine, None, Vec::new());
    let (_, cx) = open(cx, engine.clone());
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("bookmarks.title").as_ref()));
    assert!(contains_text(&shown, t!("bookmarks.count", count = 0).as_ref()));
    assert!(contains_text(&shown, t!("bookmarks.empty-title").as_ref()));
    assert!(contains_text(&shown, t!("bookmarks.empty-help").as_ref()));
}
