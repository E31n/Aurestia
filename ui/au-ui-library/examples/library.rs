//! Songs, albums and artists, on its own.

use au_contracts::engine::{
    AlbumDetail, AlbumFilter, AlbumPage, AlbumSort, ArtistDetail, ArtistPage, LibrarySlice, Query, QueryResult,
    TrackFilter, TrackPage, TrackSort, TrackSortKey,
};
use au_contracts::ids::{AlbumId, ArtistId, TrackId};
use au_contracts::model::{Album, AlbumRef, Artist, ArtistRef, Track, TrackState, Trim};
use au_contracts::nav::{Route, RouteKind};
use au_testkit::FakeEngine;
use au_ui_kit::controls::{Selectable as _, button};
use au_ui_kit::{Nav, Registry, Tokens, UiCx, t};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyView, App, AppContext as _, Bounds, Context, IntoElement, ParentElement, Render, Styled, Subscription, TaskExt,
    Window, WindowBounds, WindowOptions, div, px, size,
};

struct Demo {
    ui: UiCx,
    route: Route,
    view: AnyView,
    _history: Subscription,
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let route = self.ui.nav.current(cx);
        if self.route != route {
            self.route = route;
            self.view = Registry::open(self.route.clone(), &self.ui, window, cx);
        }
        let tokens = *Tokens::get(cx);
        let views = [
            (RouteKind::Tracks, None, t!("library.songs-title")),
            (RouteKind::Albums, None, t!("library.albums-title")),
            (RouteKind::Album, Some(1i64), t!("library.album-page-title")),
            (RouteKind::Artists, None, t!("library.artists-title")),
            (RouteKind::Artist, Some(1i64), t!("library.artist-page-title")),
        ];
        let bar = views
            .into_iter()
            .enumerate()
            .fold(h_flex().gap_2().p_3(), |bar, (index, (kind, id, label))| {
                let nav = self.ui.nav.clone();
                let target = route_for(kind, id);
                let selected = self.route.kind == kind && self.route.id == id;
                bar.child(
                    button(("demo-view", index), label)
                        .selected(selected)
                        .on_click(move |_, _, cx| nav.go(target.clone(), cx)),
                )
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(bar)
            .child(div().flex_1().min_h_0().child(self.view.clone()))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(au_ui_kit::Assets)
        .run(|cx: &mut App| {
            au_ui_kit::init(cx);
            let engine = FakeEngine::new();
            seed(&engine);
            let ui = UiCx {
                engine: engine.clone(),
                nav: Nav::new(route_for(RouteKind::Tracks, None), cx),
            };
            ui.share(cx);
            let mut registry = Registry::default();
            au_ui_library::register(&mut registry);
            registry.install(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1280.0), px(800.0)),
                    cx,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                let route = ui.nav.current(cx);
                let view = Registry::open(route.clone(), &ui, window, cx);
                let history = ui.nav.history().clone();
                cx.new(move |cx| Demo {
                    ui,
                    route,
                    view,
                    _history: cx.observe(&history, |_, _, cx| cx.notify()),
                })
            })
            .detach_and_log_err(cx);
        });
}

fn route_for(kind: RouteKind, id: Option<i64>) -> Route {
    Route { kind, id, text: None }
}

fn seed(engine: &FakeEngine) {
    let midnight = artist(1, "The Midnight Ensemble", 2, 6);
    let guest = artist(2, "Guest Voices", 1, 2);

    let amber_one = vec![
        on_album(
            track(1, "First Light", (1, "The Midnight Ensemble")),
            (1, "Nocturne in Amber"),
            1,
            1,
        ),
        on_album(
            track(2, "Amber Rooms", (1, "The Midnight Ensemble")),
            (1, "Nocturne in Amber"),
            1,
            2,
        ),
        on_album(
            track(3, "Slow Motion", (1, "The Midnight Ensemble")),
            (1, "Nocturne in Amber"),
            1,
            3,
        ),
    ];
    let amber_two = vec![
        on_album(
            track(4, "Afterglow", (1, "The Midnight Ensemble")),
            (1, "Nocturne in Amber"),
            2,
            1,
        ),
        on_album(
            track(5, "Last Train", (1, "The Midnight Ensemble")),
            (1, "Nocturne in Amber"),
            2,
            2,
        ),
    ];
    let signals_tracks = vec![
        on_album(
            track(6, "Quiet Signals", (1, "The Midnight Ensemble")),
            (2, "Quiet Signals"),
            1,
            1,
        ),
        on_album(
            track(7, "Paper Moon", (1, "The Midnight Ensemble")),
            (2, "Quiet Signals"),
            1,
            2,
        ),
        on_album(
            track(8, "Blue Hour", (1, "The Midnight Ensemble")),
            (2, "Quiet Signals"),
            1,
            3,
        ),
    ];
    let collab_tracks = vec![
        on_album(
            track(9, "Shared Stage", (2, "Guest Voices")),
            (3, "Late Collaborations"),
            1,
            1,
        ),
        on_album(
            track(10, "Distant Bells", (1, "The Midnight Ensemble")),
            (3, "Late Collaborations"),
            1,
            2,
        ),
    ];

    let mut amber = album(1, "Nocturne in Amber", Some((1, "The Midnight Ensemble")), false);
    amber.track_count = (amber_one.len() + amber_two.len()) as u32;
    amber.duration_ms = amber_one
        .iter()
        .chain(amber_two.iter())
        .map(|track| u64::from(track.duration_ms))
        .sum();
    let mut signals = album(2, "Quiet Signals", Some((1, "The Midnight Ensemble")), false);
    signals.track_count = signals_tracks.len() as u32;
    signals.duration_ms = signals_tracks.iter().map(|track| u64::from(track.duration_ms)).sum();
    let mut collab = album(3, "Late Collaborations", Some((2, "Guest Voices")), true);
    collab.track_count = collab_tracks.len() as u32;
    collab.duration_ms = collab_tracks.iter().map(|track| u64::from(track.duration_ms)).sum();

    let all_tracks: Vec<Track> = amber_one
        .iter()
        .chain(amber_two.iter())
        .chain(signals_tracks.iter())
        .chain(collab_tracks.iter())
        .cloned()
        .collect();
    engine.set_library(LibrarySlice {
        tracks: all_tracks.len() as u32,
        albums: 3,
        artists: 2,
        total_ms: 0,
        analysed: 0,
        revision: 1,
    });
    const SORTS: [TrackSortKey; 8] = [
        TrackSortKey::Title,
        TrackSortKey::Artist,
        TrackSortKey::Album,
        TrackSortKey::Added,
        TrackSortKey::LastPlayed,
        TrackSortKey::PlayCount,
        TrackSortKey::Duration,
        TrackSortKey::Rating,
    ];
    for by in SORTS {
        for descending in [false, true] {
            engine.answer(
                Query::Tracks {
                    filter: TrackFilter::All,
                    sort: TrackSort { by, descending },
                    offset: 0,
                    limit: 200,
                },
                QueryResult::Tracks(TrackPage {
                    items: all_tracks.clone(),
                    total: all_tracks.len() as u32,
                    offset: 0,
                }),
            );
        }
    }
    engine.answer(
        Query::Albums {
            filter: AlbumFilter::All,
            sort: AlbumSort::default(),
            offset: 0,
            limit: 200,
        },
        QueryResult::Albums(AlbumPage {
            items: vec![amber.clone(), signals.clone(), collab.clone()],
            total: 3,
            offset: 0,
        }),
    );
    engine.answer(
        Query::Artists { offset: 0, limit: 200 },
        QueryResult::Artists(ArtistPage {
            items: vec![midnight.clone(), guest.clone()],
            total: 2,
            offset: 0,
        }),
    );
    engine.answer(
        Query::Album { id: AlbumId(1) },
        QueryResult::Album(AlbumDetail {
            album: amber.clone(),
            discs: vec![amber_one.clone(), amber_two.clone()],
        }),
    );
    engine.answer(
        Query::Album { id: AlbumId(2) },
        QueryResult::Album(AlbumDetail {
            album: signals.clone(),
            discs: vec![signals_tracks.clone()],
        }),
    );
    engine.answer(
        Query::Album { id: AlbumId(3) },
        QueryResult::Album(AlbumDetail {
            album: collab.clone(),
            discs: vec![collab_tracks.clone()],
        }),
    );
    engine.answer(
        Query::Artist { id: ArtistId(1) },
        QueryResult::Artist(ArtistDetail {
            artist: midnight,
            albums: vec![amber.clone(), signals],
            appears_on: vec![collab.clone()],
            top: amber_one,
        }),
    );
    engine.answer(
        Query::Artist { id: ArtistId(2) },
        QueryResult::Artist(ArtistDetail {
            artist: guest,
            albums: vec![collab],
            appears_on: vec![amber],
            top: collab_tracks,
        }),
    );
}

fn artist(id: i64, name: &str, album_count: u32, track_count: u32) -> Artist {
    Artist {
        id: ArtistId(id),
        name: name.to_owned(),
        album_count,
        track_count,
        cover: None,
    }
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
