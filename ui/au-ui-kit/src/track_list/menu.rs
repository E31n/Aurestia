//! The menu of a song or of a selection.

use au_contracts::engine::{
    DownloadIntent, Intent, LibraryIntent, PlayTarget, PlaylistIntent, Query, QueryResult, QueueIntent, Start,
};
use au_contracts::ids::{AlbumId, ArtistId, TrackId};
use au_contracts::model::{Playlist, Track};
use au_contracts::nav::{Route, RouteKind};
use gpui_kit::component::Icon;
use gpui_kit::component::table::TableState;
use gpui_kit::{App, Context, Entity, SharedString, Window};

use super::delegate::{Chosen, MenuAction, TrackDelegate};
use crate::controls::{IconName, PopupMenu, PopupMenuItem, menu_item};
use crate::registry::UiCx;
use crate::t;

/// The entries of a track menu. Add them with [`Menu::apply`] to a `PopupMenu`'s context or dropdown builder.
#[derive(Clone)]
pub struct Menu {
    ui: UiCx,
    origin: Origin,
    info: Option<TrackInfo>,
}

#[derive(Clone)]
enum Origin {
    Ids {
        ids: Vec<TrackId>,
        start: Option<TrackId>,
    },
    Rows {
        table: Entity<TableState<TrackDelegate>>,
        chosen: Chosen,
    },
}

#[derive(Clone, Copy, Default)]
pub(super) struct TrackInfo {
    pub album: Option<AlbumId>,
    pub artist: Option<ArtistId>,
}

impl TrackInfo {
    pub fn from_track(track: &Track) -> Self {
        Self {
            album: track.album.as_ref().map(|album| album.id),
            artist: track.artists.first().map(|artist| artist.id),
        }
    }
}

/// The menu for these songs: play, play next, add to the queue, like, add to a playlist, go to the album or artist,
/// download.
pub fn track_menu(ids: Vec<TrackId>, cx: &UiCx) -> Menu {
    let start = ids.first().copied();
    Menu {
        ui: cx.clone(),
        origin: Origin::Ids { ids, start },
        info: None,
    }
}

impl Menu {
    pub(super) fn rows(
        ui: UiCx,
        table: Entity<TableState<TrackDelegate>>,
        chosen: Chosen,
        info: Option<TrackInfo>,
    ) -> Self {
        Self {
            ui,
            origin: Origin::Rows { table, chosen },
            info,
        }
    }

    /// Adds the entries to `menu`, which is being built for an open menu.
    pub fn apply(self, menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        let template = self.clone();
        let menu = self.build(menu, window, cx, self.info);
        if self.info.is_none()
            && let Origin::Ids { ids, .. } = &self.origin
            && !ids.is_empty()
        {
            let ids = ids.clone();
            let ui = self.ui.clone();
            cx.spawn_in(&*window, async move |menu, cx| {
                let answer = ui.engine.query(Query::TracksByIds { ids }).await;
                let info = match answer {
                    Ok(QueryResult::Tracks(page)) => page.items.first().map(TrackInfo::from_track),
                    _ => None,
                };
                let Some(info) = info else {
                    return;
                };
                let _ = cx.update(|window, cx| {
                    let _ = menu.update(cx, |menu, cx| {
                        menu.rebuild(window, cx, |menu, window, cx| {
                            template.build(menu, window, cx, Some(info))
                        });
                    });
                });
            })
            .detach();
        }
        menu
    }

    /// Adds the entries for rows of a table, whose context has no popup menu to rebuild.
    pub(super) fn apply_in(self, menu: PopupMenu, window: &mut Window, cx: &mut App) -> PopupMenu {
        self.build(menu, window, cx, self.info)
    }

    fn build(&self, mut menu: PopupMenu, window: &mut Window, cx: &mut App, info: Option<TrackInfo>) -> PopupMenu {
        menu = menu
            .item(entry(
                t!("kit.menu.play"),
                IconName::Play,
                &self.origin,
                &self.ui,
                MenuAction::Play,
            ))
            .item(entry(
                t!("kit.menu.play-next"),
                IconName::ListStart,
                &self.origin,
                &self.ui,
                MenuAction::PlayNext,
            ))
            .item(entry(
                t!("kit.menu.add-to-queue"),
                IconName::ListPlus,
                &self.origin,
                &self.ui,
                MenuAction::Append,
            ))
            .separator()
            .item(entry(
                t!("kit.menu.like"),
                IconName::Heart,
                &self.origin,
                &self.ui,
                MenuAction::Like,
            ));

        let submenu_origin = self.origin.clone();
        let submenu_ui = self.ui.clone();
        let submenu = PopupMenu::build(window, cx, move |submenu, window, cx| {
            let origin = submenu_origin;
            let ui = submenu_ui;
            let waiting =
                submenu.item(menu_item(t!("kit.menu.loading"), IconName::ListMusic, |_, _| {}).disabled(true));
            cx.spawn_in(&*window, async move |menu, cx| {
                let answer = ui.engine.query(Query::Playlists).await;
                let playlists = match answer {
                    Ok(QueryResult::Playlists(playlists)) => playlists,
                    _ => Vec::new(),
                };
                let _ = cx.update(|window, cx| {
                    let _ = menu.update(cx, |menu, cx| {
                        menu.rebuild(window, cx, |menu, _, _| playlist_entries(menu, playlists, origin, ui));
                    });
                });
            })
            .detach();
            waiting
        });
        let submenu_label = t!("kit.menu.add-to-playlist");
        menu = menu.item(
            PopupMenuItem::submenu(submenu_label, submenu).icon(Icon::new(IconName::ListMusic)),
        );

        menu = menu.separator();
        menu = match info.and_then(|info| info.album) {
            Some(album) => {
                let ui = self.ui.clone();
                menu.item(menu_item(
                    t!("kit.menu.go-to-album"),
                    IconName::Disc3,
                    move |_, cx| {
                        ui.nav.go(
                            Route {
                                kind: RouteKind::Album,
                                id: Some(album.0),
                                text: None,
                            },
                            cx,
                        );
                    },
                ))
            }
            None => menu.item(
                menu_item(t!("kit.menu.go-to-album"), IconName::Disc3, |_, _| {}).disabled(true),
            ),
        };
        menu = match info.and_then(|info| info.artist) {
            Some(artist) => {
                let ui = self.ui.clone();
                menu.item(menu_item(
                    t!("kit.menu.go-to-artist"),
                    IconName::UserRound,
                    move |_, cx| {
                        ui.nav.go(
                            Route {
                                kind: RouteKind::Artist,
                                id: Some(artist.0),
                                text: None,
                            },
                            cx,
                        );
                    },
                ))
            }
            None => menu.item(
                menu_item(t!("kit.menu.go-to-artist"), IconName::UserRound, |_, _| {}).disabled(true),
            ),
        };
        menu.separator().item(entry(
            t!("kit.menu.download"),
            IconName::Download,
            &self.origin,
            &self.ui,
            MenuAction::Download,
        ))
    }
}

fn entry(
    label: impl Into<SharedString>,
    icon: IconName,
    origin: &Origin,
    ui: &UiCx,
    action: MenuAction,
) -> PopupMenuItem {
    let origin = origin.clone();
    let ui = ui.clone();
    menu_item(label, icon, move |_, cx| {
        run_origin(origin.clone(), action, &ui, cx);
    })
}

fn playlist_entries(mut menu: PopupMenu, playlists: Vec<Playlist>, origin: Origin, ui: UiCx) -> PopupMenu {
    if playlists.is_empty() {
        return menu.item(
            menu_item(t!("kit.menu.no-playlists"), IconName::ListMusic, |_, _| {}).disabled(true),
        );
    }
    for playlist in playlists {
        let id = playlist.id;
        menu = menu.item(entry(
            playlist.name,
            IconName::ListMusic,
            &origin,
            &ui,
            MenuAction::AddToPlaylist(id),
        ));
    }
    menu
}

fn run_origin(origin: Origin, action: MenuAction, ui: &UiCx, cx: &mut App) {
    match origin {
        Origin::Ids { ids, start } => {
            if ids.is_empty() {
                return;
            }
            let what = PlayTarget::Tracks(ids);
            let start = start.map(Start::Song).unwrap_or(Start::First);
            dispatch_action(ui, action, what, start);
        }
        Origin::Rows { table, chosen } => {
            table.update(cx, |state, cx| {
                state.delegate_mut().perform_menu_action(chosen, action, cx);
            });
        }
    }
}

pub(super) fn dispatch_action(ui: &UiCx, action: MenuAction, what: PlayTarget, start: Start) {
    let intent = match action {
        MenuAction::Play => Intent::Queue(QueueIntent::Play {
            what,
            start,
            shuffle: None,
        }),
        MenuAction::PlayNext => Intent::Queue(QueueIntent::PlayNext { what }),
        MenuAction::Append => Intent::Queue(QueueIntent::Append { what }),
        MenuAction::Like => Intent::Library(LibraryIntent::SetLiked { what, on: true }),
        MenuAction::AddToPlaylist(id) => Intent::Playlist(PlaylistIntent::Add { id, what }),
        MenuAction::Download => {
            let quality = ui.engine.slices().settings.borrow().downloads_quality();
            Intent::Download(DownloadIntent::Add { what, quality })
        }
    };
    ui.engine.dispatch(intent);
}
