//! Playlists and liked songs, driven with the fake engine.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{
    Intent, LibrarySlice, PlaylistIntent, Query, QueryResult, SourceState, SourceStatus, SourcesSlice, Spot,
    TrackFilter, TrackPage, TrackSort,
};
use au_contracts::ids::{ArtistId, PlaylistId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, Playlist, PlaylistKind, ReplayGain, SyncState, Track, TrackState,
    TrackVersion, Trim,
};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::theme::ThemeMode;
use au_testkit::FakeEngine;
use au_ui_kit::testing::{DESKTOP, shot, theme};
use au_ui_kit::{Nav, Registry, UiCx, set_theme, t};
use gpui_kit::component::Root;
use gpui_kit::test::{ClickOptions, TestWindowExt as _};
use gpui_kit::{AnyView, App, ElementId, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, Window};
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
            liked: id % 2 == 0,
            ..TrackState::default()
        },
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

fn playlist(id: i64, name: &str, sync: SyncState, tracks: &[Track]) -> Playlist {
    Playlist {
        id: PlaylistId(id),
        name: name.to_owned(),
        kind: PlaylistKind::Manual,
        track_count: tracks.len() as u32,
        duration_ms: tracks.iter().map(|track| u64::from(track.duration_ms)).sum(),
        cover: None,
        source: (sync != SyncState::LocalOnly).then_some(SourceId(2)),
        sync,
        updated_at: 1_700_000_000_000,
        rules: None,
    }
}

fn answer_playlists(engine: &FakeEngine, playlists: &[Playlist]) {
    engine.answer(Query::Playlists, QueryResult::Playlists(playlists.to_vec()));
    engine.set_sources(SourcesSlice {
        sources: [
            (1, "Folder", SourceKind::Local),
            (2, "North", SourceKind::Subsonic),
            (3, "South", SourceKind::Jellyfin),
        ]
        .into_iter()
        .map(|(id, name, kind)| SourceStatus {
            config: SourceConfig {
                id: SourceId(id),
                kind,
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
            capabilities: Capabilities::PLAYLISTS_WRITE,
        })
        .collect(),
        ..SourcesSlice::default()
    });
    engine.answer(
        Query::PlaylistSources,
        QueryResult::PlaylistSources(
            playlists
                .iter()
                .map(|p| (p.id, vec![p.source.unwrap_or(SourceId(1))]))
                .collect(),
        ),
    );
}

fn version(id: i64) -> TrackVersion {
    TrackVersion {
        id: VersionId(id),
        source: SourceId(id),
        item: "private/folder/song?token=hidden".into(),
        title: String::new(),
        album: None,
        format: AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            bitrate_kbps: None,
        },
        size_bytes: None,
        availability: if id == 1 {
            Availability::Local
        } else {
            Availability::Online
        },
        gain: ReplayGain::default(),
    }
}

fn answer_items(engine: &FakeEngine, id: PlaylistId, tracks: &[Track]) {
    engine.answer(
        Query::PlaylistItems {
            id,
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

fn answer_liked_count(engine: &FakeEngine, total: u32) {
    engine.answer(
        Query::Tracks {
            filter: TrackFilter::Liked,
            sort: TrackSort::default(),
            offset: 0,
            limit: 1,
        },
        QueryResult::Tracks(TrackPage {
            items: Vec::new(),
            total,
            offset: 0,
        }),
    );
}

fn answer_liked(engine: &FakeEngine, tracks: &[Track]) {
    for limit in [200, 500] {
        engine.answer(
            Query::Tracks {
                filter: TrackFilter::Liked,
                sort: TrackSort::default(),
                offset: 0,
                limit,
            },
            QueryResult::Tracks(TrackPage {
                items: tracks.to_vec(),
                total: tracks.len() as u32,
                offset: 0,
            }),
        );
    }
}

fn library(revision: u64) -> LibrarySlice {
    LibrarySlice {
        tracks: 5,
        albums: 0,
        artists: 0,
        total_ms: 0,
        analysed: 0,
        revision,
    }
}

fn sample_tracks() -> Vec<Track> {
    vec![
        track(1, "Alpha", (1, "The Testers")),
        track(2, "Bravo", (1, "The Testers")),
        track(3, "Charlie", (2, "Other Voices")),
        track(4, "Delta", (2, "Other Voices")),
        track(5, "Echo", (3, "The Testers")),
    ]
}

fn click(cx: &mut VisualTestContext, id: impl Into<ElementId>) {
    cx.update(|window, cx| window.click(id, cx));
    frame(cx);
}

fn center_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Point<Pixels> {
    frame(cx);
    let id = id.into();
    cx.update(|window, _| window.find(id).bounds().center())
}

fn drag_between(cx: &mut VisualTestContext, from: impl Into<ElementId>, to: impl Into<ElementId>) {
    let from = center_of(cx, from);
    let to = center_of(cx, to);
    cx.update(|window, cx| window.drag(from, to, cx));
    frame(cx);
}

fn label_of(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> Option<String> {
    cx.update(|window, _| {
        window
            .try_find(id)
            .and_then(|snapshot| snapshot.label().map(str::to_owned))
    })
}

fn moves_since(engine: &FakeEngine, before: usize) -> Vec<Intent> {
    engine
        .intents()
        .into_iter()
        .skip(before)
        .filter(|intent| matches!(intent, Intent::Playlist(PlaylistIntent::Move { .. })))
        .collect()
}

struct PlaylistsFixture {
    engine: Arc<FakeEngine>,
    tracks: Vec<Track>,
}

fn fixture(sync: SyncState) -> PlaylistsFixture {
    let tracks = sample_tracks();
    let member = playlist(1, "Road Trip", sync, &tracks);
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    answer_playlists(&engine, std::slice::from_ref(&member));
    answer_liked_count(&engine, 2);
    answer_items(&engine, member.id, &tracks);
    PlaylistsFixture { engine, tracks }
}

#[gpui_kit::test]
fn playlist_context_actions_use_the_highlighted_songs(cx: &mut TestAppContext) {
    let fix = fixture(SyncState::LocalOnly);
    let (_, cx) = open(cx, fix.engine.clone(), at(RouteKind::Playlist, Some(1)));
    frame(cx);
    click(cx, ("playlist-row", 0usize));
    let _keys = cx.update(|_, cx| {
        cx.intercept_keystrokes(|event, _, _| {
            if event.keystroke.key == "space" {
                assert!(au_ui_kit::player_keys::control_owns_key(event));
            }
        })
    });
    key(cx, "space");
    cx.update(|w, c| w.right_click(("playlist-row", 1usize), c));
    frame(cx);
    assert_eq!(
        cx.update(|w, _| w.find(("playlist-row", 0usize)).selected()),
        Some(false)
    );
    assert_eq!(
        cx.update(|w, _| w.find(("playlist-row", 1usize)).selected()),
        Some(true)
    );
    key(cx, "escape");
    let shift = ClickOptions::new()
        .with_button(gpui_kit::MouseButton::Right)
        .with_modifiers(Modifiers {
            shift: true,
            ..Default::default()
        });
    cx.update(|w, c| w.click_with_options(("playlist-row", 3usize), shift, c));
    frame(cx);
    for row in 1..=3usize {
        assert_eq!(cx.update(|w, _| w.find(("playlist-row", row)).selected()), Some(true));
    }
    assert!(
        !fix.engine
            .intents()
            .iter()
            .any(|intent| matches!(intent, Intent::Queue(_)))
    );
    key(cx, "down down enter");
    assert_eq!(
        fix.engine.intents().last(),
        Some(&Intent::Queue(au_contracts::engine::QueueIntent::PlayNext {
            what: au_contracts::engine::PlayTarget::Tracks(vec![TrackId(2), TrackId(3), TrackId(4)]),
        }))
    );
}

#[gpui_kit::test]
fn drop_position(cx: &mut TestAppContext) {
    let fix = fixture(SyncState::LocalOnly);
    let engine = fix.engine.clone();
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlist, Some(1)));
    frame(cx);
    assert!(
        label_of(cx, ("playlist-row", 0usize)).is_some(),
        "the first song is shown"
    );

    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 2usize), ("playlist-drop", 0usize));
    assert_eq!(
        moves_since(&engine, before),
        vec![Intent::Playlist(PlaylistIntent::Move {
            id: PlaylistId(1),
            from: Spot {
                index: 2,
                track: TrackId(3),
            },
            to: 0,
        })],
        "dropping at the top moves the song to the first place"
    );

    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 0usize), ("playlist-drop", 5usize));
    assert_eq!(
        moves_since(&engine, before),
        vec![Intent::Playlist(PlaylistIntent::Move {
            id: PlaylistId(1),
            from: Spot {
                index: 0,
                track: TrackId(1),
            },
            to: 4,
        })],
        "dropping at the end moves the song to the last place"
    );

    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 1usize), ("playlist-drop", 3usize));
    assert_eq!(
        moves_since(&engine, before),
        vec![Intent::Playlist(PlaylistIntent::Move {
            id: PlaylistId(1),
            from: Spot {
                index: 1,
                track: TrackId(2),
            },
            to: 2,
        })],
        "dropping between rows below the song counts the song it left"
    );

    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 3usize), ("playlist-drop", 1usize));
    assert_eq!(
        moves_since(&engine, before),
        vec![Intent::Playlist(PlaylistIntent::Move {
            id: PlaylistId(1),
            from: Spot {
                index: 3,
                track: TrackId(4),
            },
            to: 1,
        })],
        "dropping between rows above the song names the gap's place"
    );

    let modifier = cx.update(|_, cx| Modifiers::secondary_key(cx));
    cx.update(|window, cx| window.click_with_modifiers(("playlist-row", 1usize), modifier, cx));
    frame(cx);
    cx.update(|window, cx| window.click_with_modifiers(("playlist-row", 3usize), modifier, cx));
    frame(cx);
    frame(cx);
    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 1usize), ("playlist-drop", 5usize));
    assert_eq!(
        moves_since(&engine, before),
        vec![
            Intent::Playlist(PlaylistIntent::Move {
                id: PlaylistId(1),
                from: Spot {
                    index: 3,
                    track: TrackId(4),
                },
                to: 4,
            }),
            Intent::Playlist(PlaylistIntent::Move {
                id: PlaylistId(1),
                from: Spot {
                    index: 1,
                    track: TrackId(2),
                },
                to: 3,
            }),
        ],
        "several dragged songs go to the end and keep their order"
    );

    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 1usize), ("playlist-drop", 1usize));
    assert!(
        moves_since(&engine, before).is_empty(),
        "dropping where it was sends nothing"
    );
}

#[gpui_kit::test]
fn conflict_banner(cx: &mut TestAppContext) {
    let fix = fixture(SyncState::Conflict);
    let engine = fix.engine.clone();
    let length = au_ui_library_length(&fix.tracks);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlist, Some(1)));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("playlists.conflict-title").as_ref()));
    assert!(contains_text(&shown, "Road Trip"));
    assert!(contains_text(&shown, t!("kit.songs", count = 5).as_ref()));
    assert!(contains_text(&shown, &length));
    assert!(contains_text(&shown, t!("playlists.conflict-theirs").as_ref()));
    let keep = t!("playlists.conflict-keep-mine").to_string();
    let take = t!("playlists.conflict-take-theirs").to_string();
    assert!(named(&shown, "Button", &keep), "{shown:?}");
    assert!(named(&shown, "Button", &take), "{shown:?}");

    click(cx, "playlist-keep-mine");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::KeepMine { id: PlaylistId(1) }))
    );
    click(cx, "playlist-take-theirs");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::TakeTheirs { id: PlaylistId(1) }))
    );
}

fn au_ui_library_length(tracks: &[Track]) -> String {
    let total = tracks.iter().map(|track| u64::from(track.duration_ms)).sum::<u64>() / 1000;
    let minutes = total / 60;
    let seconds = total % 60;
    format!("{minutes}:{seconds:02}")
}

#[gpui_kit::test]
fn sync_badges(cx: &mut TestAppContext) {
    let tracks = sample_tracks();
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    let playlists = vec![
        playlist(1, "On Device", SyncState::LocalOnly, &tracks[..1]),
        playlist(2, "In Sync", SyncState::Synced, &tracks[..2]),
        playlist(3, "Waiting", SyncState::Pending, &tracks[..3]),
        playlist(4, "Clashing", SyncState::Conflict, &tracks[..4]),
    ];
    answer_playlists(&engine, &playlists);
    answer_liked_count(&engine, 2);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlists, None));
    frame(cx);
    let shown = tree_nodes(cx);
    for key in [
        "playlists.sync-local",
        "playlists.sync-synced",
        "playlists.sync-waiting",
        "playlists.sync-conflict",
    ] {
        let label = t!(key).to_string();
        assert!(contains_text(&shown, &label), "missing {label}: {shown:?}");
    }
    assert!(contains_text(&shown, t!("playlists.liked-songs").as_ref()));
    assert!(contains_text(&shown, t!("kit.songs", count = 2).as_ref()));
}

#[gpui_kit::test]
fn mixed_sources_override_synced_and_label_effective_versions(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut tracks = sample_tracks();
    tracks.truncate(3);
    tracks[0].versions = vec![version(1), version(2)];
    let mut missing = version(2);
    missing.availability = Availability::Missing;
    tracks[1].versions = vec![missing, version(3), version(1)];
    tracks[2].versions = vec![version(3)];
    let member = playlist(1, "Mix", SyncState::Synced, &tracks);
    answer_playlists(&engine, std::slice::from_ref(&member));
    answer_items(&engine, member.id, &tracks);
    engine.answer(
        Query::PlaylistSources,
        QueryResult::PlaylistSources(vec![(member.id, vec![SourceId(1), SourceId(2), SourceId(3)])]),
    );
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlist, Some(1)));
    let shown = tree_nodes(cx);
    let first = cx.update(|w, _| w.find(("playlist-song-source", 0usize)).bounds());
    let last = cx.update(|w, _| w.find(("playlist-song-source", 2usize)).bounds());
    let row = cx.update(|w, _| w.find(("playlist-row", 0usize)).bounds());
    assert_eq!(first.left(), last.left());
    assert!(first.left() > row.center().x && first.right() < row.right());
    assert!(contains_text(&shown, t!("playlists.source-many-local").as_ref()));
    assert!(contains_text(&shown, t!("playlists.sync-local").as_ref()));
    assert!(!contains_text(&shown, t!("playlists.sync-synced").as_ref()));
    for (slot, name) in ["North", "Folder", "South"].into_iter().enumerate() {
        assert!(label_of(cx, ("playlist-row", slot)).unwrap().contains(name));
    }
    assert!(cx.update(|window, _| window.try_find("playlist-share").is_none()));
    engine.answer(
        Query::PlaylistSources,
        QueryResult::PlaylistSources(vec![(member.id, vec![SourceId(1), SourceId(2)])]),
    );
    engine.set_library(library(2));
    frame(cx);
    assert!(contains_text(
        &tree_nodes(cx),
        t!("playlists.source-plus-local", name = "North").as_ref()
    ));
    assert!(cx.update(|window, _| window.try_find("playlist-share").is_none()));
}

#[gpui_kit::test]
fn share_copies_only_song_metadata_and_requires_known_sources(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let mut tracks = sample_tracks();
    tracks.truncate(2);
    tracks[0].versions = vec![version(1), version(2)];
    tracks[1].versions = vec![version(2)];
    let member = playlist(1, "Mix", SyncState::Synced, &tracks);
    answer_playlists(&engine, std::slice::from_ref(&member));
    answer_items(&engine, member.id, &tracks);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlist, Some(1)));
    click(cx, "playlist-share");
    let copied = cx
        .update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
        .unwrap();
    assert_eq!(copied, "The Testers - Alpha\nThe Testers - Bravo");
    answer_items(&engine, member.id, &tracks[..1]);
    click(cx, "playlist-share");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
            .as_deref(),
        Some(copied.as_str())
    );
    tracks[0].title = "/private/song.flac".into();
    answer_items(&engine, member.id, &tracks);
    click(cx, "playlist-share");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some(copied)
    );
    engine.answer(Query::PlaylistSources, QueryResult::PlaylistSources(vec![]));
    engine.set_library(library(2));
    frame(cx);
    assert!(contains_text(&tree_nodes(cx), t!("playlists.source-unknown").as_ref()));
    assert!(cx.update(|window, _| window.try_find("playlist-share").is_none()));
}

#[gpui_kit::test]
fn empty_and_unavailable_sources_do_not_claim_synced_tracks(cx: &mut TestAppContext) {
    use au_contracts::error::{CoreError, ErrorCode};

    let engine = FakeEngine::new();
    let tracks = sample_tracks();
    let lists = [
        playlist(1, "Empty", SyncState::Pending, &[]),
        playlist(2, "Unknown", SyncState::Synced, &tracks),
        playlist(3, "Cross-server", SyncState::Synced, &tracks),
    ];
    answer_playlists(&engine, &lists);
    engine.answer(
        Query::PlaylistSources,
        QueryResult::PlaylistSources(vec![
            (PlaylistId(1), Vec::new()),
            (PlaylistId(2), Vec::new()),
            (PlaylistId(3), vec![SourceId(2), SourceId(3)]),
        ]),
    );
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlists, None));
    let row = |cx: &mut VisualTestContext, slot: usize| label_of(cx, ("playlist-row", slot)).unwrap();
    assert!(row(cx, 0).contains("North"));
    assert!(row(cx, 0).contains(t!("playlists.sync-waiting").as_ref()));
    assert!(row(cx, 1).contains(t!("playlists.source-unknown").as_ref()));
    assert!(row(cx, 2).contains(t!("playlists.source-many").as_ref()));
    assert!(row(cx, 2).contains(t!("playlists.sync-local").as_ref()));
    engine.refuse(
        Query::PlaylistSources,
        CoreError::new(ErrorCode::Unsupported, "unavailable"),
    );
    engine.set_library(library(2));
    frame(cx);
    assert!(row(cx, 2).contains(t!("playlists.sync-unknown").as_ref()));
}

#[gpui_kit::test]
fn new_playlist_chooses_remote_or_unsynced_storage(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    answer_playlists(&engine, &[]);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlists, None));
    for (choice, source) in [
        (ElementId::from(("create-playlist-source", 1usize)), Some(SourceId(2))),
        (ElementId::from("create-playlist-multiple"), None),
        (ElementId::from(("create-playlist-source", 0usize)), None),
    ] {
        click(cx, "playlist-new");
        cx.simulate_input("Evening");
        frame(cx);
        click(cx, choice);
        click(cx, "create-playlist-submit");
        assert_eq!(
            engine.intents().last(),
            Some(&Intent::Playlist(PlaylistIntent::Create {
                name: "Evening".into(),
                what: None,
                source,
            }))
        );
    }
    assert_eq!(engine.intents().len(), 3);
}

#[gpui_kit::test]
fn imported_tracks_and_name_survive_the_destination_picker(cx: &mut TestAppContext) {
    use au_contracts::engine::PlayTarget;

    let engine = FakeEngine::new();
    answer_playlists(&engine, &[]);
    let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Playlists, None));
    let songs = PlayTarget::Tracks(vec![TrackId(8), TrackId(3)]);
    cx.update(|window, cx| {
        au_ui_kit::track_list::open_playlist_creator(
            Some(("Road Trip".into(), t!("kit.songs", count = 2))),
            Some(songs.clone()),
            ui,
            window,
            cx,
        );
    });
    frame(cx);
    assert!(engine.intents().is_empty());
    click(cx, ("create-playlist-source", 2usize));
    click(cx, "create-playlist-submit");
    assert_eq!(
        engine.intents(),
        vec![Intent::Playlist(PlaylistIntent::Create {
            name: "Road Trip".into(),
            what: Some(songs),
            source: Some(SourceId(3)),
        })]
    );
}

#[gpui_kit::test]
fn sorting_is_only_a_view(cx: &mut TestAppContext) {
    let tracks = vec![
        track(1, "Zulu", (1, "The Testers")),
        track(2, "Alpha", (1, "The Testers")),
        track(3, "Mike", (2, "Other Voices")),
    ];
    let member = playlist(1, "Road Trip", SyncState::LocalOnly, &tracks);
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    answer_playlists(&engine, std::slice::from_ref(&member));
    answer_items(&engine, member.id, &tracks);
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlist, Some(1)));
    frame(cx);
    assert!(
        label_of(cx, ("playlist-row", 0usize)).is_some_and(|label| label.contains("Zulu")),
        "playlist order is shown first"
    );

    click(cx, "playlist-sort");
    frame(cx);
    key(cx, "down down");
    key(cx, "enter");
    frame(cx);
    assert!(
        engine.intents().is_empty(),
        "sorting sends nothing to the engine: {:?}",
        engine.intents()
    );
    let hint = t!("playlists.sorted-hint", by = t!("playlists.sort-title").to_string()).to_string();
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, &hint), "the hint is shown: {shown:?}");
    assert!(
        label_of(cx, ("playlist-row", 0usize)).is_some_and(|label| label.contains("Alpha")),
        "rows are sorted by title"
    );
    assert!(
        label_of(cx, ("playlist-row", 2usize)).is_some_and(|label| label.contains("Zulu")),
        "rows are sorted by title"
    );

    click(cx, ("playlist-row", 1usize));
    cx.update(|window, cx| {
        window.click_with_modifiers(
            ("playlist-row", 2usize),
            Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        )
    });
    frame(cx);
    key(cx, "delete");
    assert_eq!(
        engine.intents().last(),
        Some(&Intent::Playlist(PlaylistIntent::Remove {
            id: member.id,
            spots: vec![
                Spot {
                    index: 0,
                    track: TrackId(1)
                },
                Spot {
                    index: 2,
                    track: TrackId(3)
                }
            ],
        })),
        "Shift selects neighbouring visible rows but removal addresses their original places"
    );

    drag_between(cx, ("playlist-row", 0usize), ("playlist-row", 2usize));
    assert!(
        moves_since(&engine, 0).is_empty(),
        "reordering is off while sorted: {:?}",
        engine.intents()
    );

    click(cx, "playlist-sort");
    frame(cx);
    key(cx, "down");
    key(cx, "enter");
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(
        !contains_text(&shown, &hint),
        "the hint goes when sorted by playlist order"
    );
    assert!(
        label_of(cx, ("playlist-row", 0usize)).is_some_and(|label| label.contains("Zulu")),
        "playlist order is back"
    );
    let before = engine.intents().len();
    drag_between(cx, ("playlist-row", 0usize), ("playlist-drop", 3usize));
    assert_eq!(
        moves_since(&engine, before),
        vec![Intent::Playlist(PlaylistIntent::Move {
            id: PlaylistId(1),
            from: Spot {
                index: 0,
                track: TrackId(1),
            },
            to: 2,
        })],
        "reordering works again in playlist order"
    );
}

#[gpui_kit::test]
fn playlist_selection_can_be_extended_and_cleared_without_navigation(cx: &mut TestAppContext) {
    let tracks = sample_tracks();
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    answer_playlists(
        &engine,
        &[
            playlist(1, "Morning", SyncState::LocalOnly, &tracks),
            playlist(2, "Evening", SyncState::LocalOnly, &tracks),
        ],
    );
    answer_liked_count(&engine, 2);
    let (ui, cx) = open(cx, engine, at(RouteKind::Playlists, None));
    frame(cx);
    click(cx, ("playlist-art", 2usize));
    frame(cx);
    cx.update(|w, c| {
        w.click_with_modifiers(
            ("playlist-art", 0usize),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            c,
        )
    });
    frame(cx);
    assert_eq!(
        cx.update(|w, _| w.find(("playlist-row", 0usize)).selected()),
        Some(true)
    );
    key(cx, "escape");
    frame(cx);
    assert!(cx.update(|w, _| w.try_find(("playlist-check", 1usize)).is_none()));
    assert_eq!(cx.update(|_, c| ui.nav.current(c)), at(RouteKind::Playlists, None));
    click(cx, ("playlist-art", 1usize));
    frame(cx);
    click(cx, ("playlist-art", 1usize));
    frame(cx);
    assert_eq!(cx.update(|_, c| ui.nav.current(c)), at(RouteKind::Playlist, Some(1)));
}

#[gpui_kit::test]
fn liked_songs_entry_opens(cx: &mut TestAppContext) {
    let tracks = sample_tracks();
    let liked: Vec<Track> = tracks.iter().filter(|track| track.state.liked).cloned().collect();
    let member = playlist(1, "Road Trip", SyncState::LocalOnly, &tracks);
    let engine = FakeEngine::new();
    engine.set_library(library(1));
    answer_playlists(&engine, std::slice::from_ref(&member));
    answer_liked_count(&engine, liked.len() as u32);
    answer_liked(&engine, &liked);
    {
        let (ui, cx) = open(cx, engine.clone(), at(RouteKind::Playlists, None));
        frame(cx);
        assert!(cx.update(|w, _| w.try_find(("playlist-check", 0usize)).is_none()));
        click(cx, ("playlist-art", 1usize));
        frame(cx);
        assert_eq!(cx.update(|_, cx| ui.nav.current(cx)), at(RouteKind::Playlists, None));
        cx.update(|window, _| {
            for index in 0..=1usize {
                let art = window.find(("playlist-art", index)).bounds();
                let check = window.find(("playlist-check", index)).bounds();
                assert!(check.is_contained_within(&art));
                assert!(check.right() < art.center().x && check.top() > art.center().y);
            }
        });
        click(cx, ("playlist-check", 0usize));
        frame(cx);
        click(cx, "playlists-enqueue");
        frame(cx);
        assert!(engine.intents().ends_with(&[
            Intent::Queue(au_contracts::engine::QueueIntent::Append {
                what: au_contracts::engine::PlayTarget::Playlist(member.id)
            }),
            Intent::Queue(au_contracts::engine::QueueIntent::Append {
                what: au_contracts::engine::PlayTarget::Liked
            }),
        ]));
        click(cx, "liked-songs-row");
        frame(cx);
        assert_eq!(cx.update(|w, _| w.find("liked-songs-row").selected()), Some(true));
        click(cx, "liked-songs-row");
        assert_eq!(
            cx.update(|_, cx| ui.nav.current(cx)),
            Route {
                kind: RouteKind::Playlist,
                id: None,
                text: None,
            }
        );
    }

    let engine = FakeEngine::new();
    engine.set_library(library(1));
    answer_liked(&engine, &liked);
    let (_, cx) = open(cx, engine, at(RouteKind::Playlist, None));
    frame(cx);
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("playlists.liked-songs").as_ref()));
    assert!(
        label_of(cx, ("track-row", 0usize)).is_some_and(|label| label.contains("Bravo")),
        "the liked songs are listed"
    );
    assert!(
        label_of(cx, ("track-row", 1usize)).is_some_and(|label| label.contains("Delta")),
        "the liked songs are listed"
    );
}

#[test]
fn playlists_page_in_dark() {
    let build = |window: &mut Window, cx: &mut App| {
        let tracks = sample_tracks();
        let engine = FakeEngine::new();
        engine.set_library(library(1));
        let playlists = vec![
            playlist(1, "Road Trip", SyncState::LocalOnly, &tracks[..3]),
            playlist(2, "Late Night", SyncState::Synced, &tracks[..4]),
            playlist(3, "Waiting", SyncState::Pending, &tracks[..2]),
        ];
        answer_playlists(&engine, &playlists);
        answer_liked_count(&engine, 2);
        screenshot(window, cx, engine, at(RouteKind::Playlists, None))
    };
    shot("playlists/playlists-dark", DESKTOP, ThemeMode::Dark, build);
    au_ui_kit::testing::shot_after(
        "playlists/playlists-selected",
        DESKTOP,
        ThemeMode::Dark,
        build,
        |window, cx| {
            window.click(("playlist-art", 1usize), cx);
            window.draw(cx).clear(cx);
            window.click(("playlist-check", 3usize), cx);
        },
    );
}

#[test]
fn playlist_page_in_dark() {
    au_ui_kit::testing::shot_after(
        "playlists/playlist-dark",
        DESKTOP,
        ThemeMode::Dark,
        |window, cx| {
            let mut tracks = sample_tracks();
            for (i, track) in tracks.iter_mut().enumerate() {
                track.versions = vec![version(if i % 2 == 0 { 1 } else { 2 })];
            }
            let member = playlist(1, "Road Trip", SyncState::Synced, &tracks);
            let engine = FakeEngine::new();
            engine.set_library(library(1));
            answer_playlists(&engine, std::slice::from_ref(&member));
            answer_items(&engine, member.id, &tracks);
            engine.answer(
                Query::PlaylistSources,
                QueryResult::PlaylistSources(vec![(member.id, vec![SourceId(1), SourceId(2)])]),
            );
            screenshot(window, cx, engine, at(RouteKind::Playlist, Some(member.id.0)))
        },
        |w, cx| w.click(("playlist-row", 1usize), cx),
    );
}

#[gpui_kit::test]
fn deleting_asks_first(cx: &mut TestAppContext) {
    let fix = fixture(SyncState::LocalOnly);
    let engine = fix.engine.clone();
    let (_, cx) = open(cx, engine.clone(), at(RouteKind::Playlist, Some(1)));
    frame(cx);
    let delete = Intent::Playlist(PlaylistIntent::Delete { id: PlaylistId(1) });

    click(cx, "playlist-more");
    key(cx, "up");
    key(cx, "enter");
    let question = t!("playlists.delete-title", name = "Road Trip").to_string();
    assert!(contains_text(&tree_nodes(cx), &question), "the question is on screen");
    assert!(
        !engine.intents().contains(&delete),
        "nothing is deleted before the answer"
    );

    cx.update(|window, cx| window.press("tab", cx));
    frame(cx);
    cx.update(|window, cx| window.press("enter", cx));
    frame(cx);
    assert_eq!(engine.intents().last(), Some(&delete));
}

#[gpui_kit::test]
fn first_playlist_keeps_likes_and_a_way_to_find_music(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    answer_playlists(&engine, &[]);
    answer_liked_count(&engine, 3);
    let (ui, cx) = open(cx, engine, at(RouteKind::Playlists, None));
    let shown = tree_nodes(cx);
    assert!(contains_text(&shown, t!("playlists.no-playlists-title").as_ref()));
    assert!(contains_text(&shown, t!("kit.songs", count = 3).as_ref()));
    click(cx, "playlists-start");
    assert_eq!(cx.update(|_, cx| ui.nav.current(cx)).kind, RouteKind::Tracks);
}
