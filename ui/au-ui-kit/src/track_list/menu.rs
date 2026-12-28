//! The menu of a song or of a selection.

use au_contracts::engine::{
    DownloadIntent, Intent, LibraryIntent, PlayTarget, PlaylistIntent, Query, QueryResult, QueueIntent, Start,
};
use au_contracts::ids::{AlbumId, ArtistId, SourceId, TrackId};
use au_contracts::model::{Playlist, Track};
use au_contracts::nav::{Route, RouteKind};
use au_contracts::provider::{Capabilities, SourceKind};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Subscription, TestSupportExt as _, Window, div, px, text,
};

use super::delegate::MenuAction;
use super::drag::DragTracks;
use crate::controls::{
    ButtonVariants as _, Disableable as _, IconName, PopupMenu, PopupMenuItem, button, field, field_state,
    menu_submenu, popup_menu, track_menu_item,
};
use crate::registry::UiCx;
use crate::t;
use crate::theme::Tokens;

/// The entries of a track menu. Add them with [`Menu::apply`] to a `PopupMenu`'s context or dropdown builder.
#[derive(Clone)]
pub struct Menu {
    ui: UiCx,
    origin: Origin,
    info: Option<TrackInfo>,
}

#[derive(Clone)]
enum Origin {
    Collection(PlayTarget),
    Covers(crate::grid::CoverChoice),
    Ids { ids: Vec<TrackId>, start: Option<TrackId> },
    Rows { chosen: DragTracks, start: Option<TrackId> },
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
    /// Use the displayed song's album and artist without fetching the track again.
    pub fn for_track(track: &Track, ui: &UiCx) -> Self {
        Self::for_selection(vec![track.id], track, ui)
    }

    /// Keep batch actions on the selection and navigation on the song that opened the menu.
    pub fn for_selection(ids: Vec<TrackId>, track: &Track, ui: &UiCx) -> Self {
        Self {
            info: Some(TrackInfo::from_track(track)),
            ..track_menu(ids, ui)
        }
    }

    /// Actions for a collection that already has a play button on screen.
    pub fn collection(ui: &UiCx, target: PlayTarget) -> Self {
        Self {
            ui: ui.clone(),
            origin: Origin::Collection(target),
            info: None,
        }
    }

    pub(crate) fn covers(ui: UiCx, choice: crate::grid::CoverChoice) -> Self {
        Self {
            ui,
            origin: Origin::Covers(choice),
            info: None,
        }
    }

    pub(super) fn rows(ui: UiCx, chosen: DragTracks, start: Option<TrackId>, info: Option<TrackInfo>) -> Self {
        Self {
            ui,
            origin: Origin::Rows { chosen, start },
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
            cx.spawn_in(window, async move |menu, cx| {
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
        menu = popup_menu(menu, window);
        if !matches!(self.origin, Origin::Collection(_)) {
            menu = menu.item(entry(
                t!("kit.menu.play"),
                IconName::Play,
                &self.origin,
                &self.ui,
                MenuAction::Play,
            ));
        }
        menu = menu
            .item(entry(
                t!("kit.menu.play-next"),
                IconName::ListArrowUp,
                &self.origin,
                &self.ui,
                MenuAction::PlayNext,
            ))
            .item(entry(
                t!("kit.menu.add-to-queue"),
                IconName::ListArrowDown,
                &self.origin,
                &self.ui,
                MenuAction::Append,
            ))
            .separator();
        if !matches!(self.origin, Origin::Collection(PlayTarget::Liked)) {
            menu = menu.item(entry(
                t!("kit.menu.like"),
                IconName::Heart,
                &self.origin,
                &self.ui,
                MenuAction::Like,
            ));
        }

        let submenu_origin = self.origin.clone();
        let submenu_ui = self.ui.clone();
        let submenu = PopupMenu::build(window, cx, move |submenu, window, cx| {
            let submenu = popup_menu(submenu, window);
            let origin = submenu_origin;
            let ui = submenu_ui;
            let waiting =
                submenu.item(track_menu_item(t!("kit.menu.loading"), IconName::Playlist2, |_, _| {}).disabled(true));
            cx.spawn_in(window, async move |menu, cx| {
                let answer = ui.engine.query(Query::Playlists).await;
                let playlists = match answer {
                    Ok(QueryResult::Playlists(playlists)) => playlists,
                    _ => Vec::new(),
                };
                let _ = cx.update(|window, cx| {
                    let _ = menu.update(cx, |menu, cx| {
                        menu.rebuild(window, cx, |menu, window, _| {
                            playlist_entries(popup_menu(menu, window), playlists, origin, ui)
                        });
                    });
                });
            })
            .detach();
            waiting
        });
        let submenu_label = t!("kit.menu.add-to-playlist");
        menu = menu.item(menu_submenu(submenu_label, IconName::ListPlus, submenu));

        if matches!(self.origin, Origin::Collection(_)) {
            return menu.separator().item(entry(
                t!("kit.menu.download"),
                IconName::CloudDownload,
                &self.origin,
                &self.ui,
                MenuAction::Download,
            ));
        }
        if let Origin::Covers(choice) = &self.origin {
            let route = choice.route.clone();
            let (label, icon) = if route.kind == RouteKind::Album {
                (t!("kit.menu.go-to-album"), IconName::Vinyl)
            } else {
                (t!("kit.menu.go-to-artist"), IconName::UserSpeakRounded)
            };
            let nav = self.ui.nav.clone();
            return menu
                .separator()
                .item(track_menu_item(label, icon, move |_, cx| nav.go(route.clone(), cx)))
                .item(entry(
                    t!("kit.menu.download"),
                    IconName::CloudDownload,
                    &self.origin,
                    &self.ui,
                    MenuAction::Download,
                ));
        }
        menu = menu.separator();
        menu = match info.and_then(|info| info.album) {
            Some(album) => {
                let ui = self.ui.clone();
                menu.item(track_menu_item(
                    t!("kit.menu.go-to-album"),
                    IconName::Vinyl,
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
            None => menu.item(track_menu_item(t!("kit.menu.go-to-album"), IconName::Vinyl, |_, _| {}).disabled(true)),
        };
        menu = match info.and_then(|info| info.artist) {
            Some(artist) => {
                let ui = self.ui.clone();
                menu.item(track_menu_item(
                    t!("kit.menu.go-to-artist"),
                    IconName::UserSpeakRounded,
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
                track_menu_item(t!("kit.menu.go-to-artist"), IconName::UserSpeakRounded, |_, _| {}).disabled(true),
            ),
        };
        menu.separator().item(entry(
            t!("kit.menu.download"),
            IconName::CloudDownload,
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
    track_menu_item(label, icon, move |window, cx| {
        run_origin(origin.clone(), action, &ui, window, cx);
    })
}

/// Human-readable source label for a playlist (`Local` when `source` is `None`).
pub fn playlist_source_label(source: Option<SourceId>, ui: &UiCx) -> SharedString {
    let Some(id) = source else {
        return t!("kit.menu.source-local");
    };
    let sources = ui.engine.slices().sources.borrow();
    sources
        .sources
        .iter()
        .find(|s| s.config.id == id)
        .map(|s| SharedString::from(s.config.name.clone()))
        .unwrap_or_else(|| SharedString::from(format!("#{}", id.0)))
}

/// Formats a playlist entry with its source so same-named playlists across sources stay distinct.
pub fn playlist_menu_label(playlist: &Playlist, ui: &UiCx) -> SharedString {
    let source = playlist_source_label(playlist.source, ui);
    format!("{} · {source}", playlist.name).into()
}

fn playlist_entries(mut menu: PopupMenu, playlists: Vec<Playlist>, origin: Origin, ui: UiCx) -> PopupMenu {
    let create_origin = origin.clone();
    let create_ui = ui.clone();
    menu = menu.item(track_menu_item(
        t!("kit.menu.new-playlist"),
        IconName::Add,
        move |window, cx| {
            open_create_from_origin(create_origin.clone(), create_ui.clone(), window, cx);
        },
    ));
    if playlists.is_empty() {
        return menu
            .separator()
            .item(track_menu_item(t!("kit.menu.no-playlists"), IconName::Playlist2, |_, _| {}).disabled(true));
    }
    menu = menu.separator();
    for playlist in playlists {
        let id = playlist.id;
        let label = playlist_menu_label(&playlist, &ui);
        menu = menu.item(entry(
            label,
            IconName::Playlist2,
            &origin,
            &ui,
            MenuAction::AddToPlaylist(id),
        ));
    }
    menu
}

fn open_create_from_origin(origin: Origin, ui: UiCx, window: &mut Window, cx: &mut App) {
    match origin {
        Origin::Collection(what) => open_create_playlist_dialog(what, ui, window, cx),
        Origin::Ids { ids, .. } => {
            if !ids.is_empty() {
                open_create_playlist_dialog(PlayTarget::Tracks(ids), ui, window, cx);
            }
        }
        Origin::Covers(choice) => choice.with_target(&ui, window, cx, open_create_playlist_dialog),
        Origin::Rows { chosen, .. } => chosen.with_target(&ui, window, cx, open_create_playlist_dialog),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Local,
    Multiple,
    Server(SourceId),
}

struct CreatePlaylistDialog {
    ui: UiCx,
    what: Option<PlayTarget>,
    import_summary: Option<SharedString>,
    input: Entity<InputState>,
    selected: Destination,
    _events: Subscription,
}

impl CreatePlaylistDialog {
    fn writable(status: &au_contracts::engine::SourceStatus) -> bool {
        status.config.enabled
            && status.config.kind != SourceKind::Local
            && status.capabilities.contains(Capabilities::PLAYLISTS_WRITE)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.input.read(cx).value().trim().to_owned();
        if name.is_empty() {
            return;
        }
        let source = match self.selected {
            Destination::Server(id) => {
                if !self
                    .ui
                    .engine
                    .slices()
                    .sources
                    .borrow()
                    .sources
                    .iter()
                    .any(|s| s.config.id == id && Self::writable(s))
                {
                    return;
                }
                Some(id)
            }
            Destination::Local | Destination::Multiple => None,
        };
        self.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Create {
            name,
            what: self.what.clone(),
            source,
        }));
        window.close_dialog(cx);
    }
}

impl Render for CreatePlaylistDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let sources = self.ui.engine.slices().sources.borrow();
        let servers = sources.sources.iter().filter(|s| Self::writable(s));
        let mut choices = vec![
            (Destination::Local, t!("kit.menu.source-local"), IconName::Monitor),
            (Destination::Multiple, t!("kit.menu.source-multiple"), IconName::Layers),
        ];
        choices.extend(servers.map(|s| {
            (
                Destination::Server(s.config.id),
                SharedString::from(s.config.name.clone()),
                IconName::Server,
            )
        }));
        let can_create = !self.input.read(cx).value().trim().is_empty() && choices.iter().any(|c| c.0 == self.selected);
        let mut source_row = div().flex().flex_wrap().gap_2();
        let has_server = choices.len() > 2;
        for (index, (value, label, icon)) in choices.into_iter().enumerate() {
            let id = match value {
                Destination::Local => gpui_kit::ElementId::from(("create-playlist-source", 0usize)),
                Destination::Multiple => "create-playlist-multiple".into(),
                Destination::Server(_) => ("create-playlist-source", index - 1).into(),
            };
            let mut chip = button(id, label)
                .icon(icon)
                .on_click(cx.listener(move |dialog, _, _, cx| {
                    dialog.selected = value;
                    cx.notify();
                }));
            if self.selected == value {
                chip = chip.primary();
            } else {
                chip = chip.outline();
            }
            source_row = source_row.child(chip);
        }
        let help = match self.selected {
            Destination::Local => t!("kit.menu.source-local-help"),
            Destination::Multiple => t!("kit.menu.source-multiple-help"),
            Destination::Server(_) => t!("kit.menu.source-server-help"),
        };
        div()
            .id("create-playlist-dialog")
            .test_support()
            .flex()
            .flex_col()
            .gap_3()
            .p_1()
            .w(px(360.0))
            .max_w(gpui_kit::relative(0.9))
            .child(
                div()
                    .text_size(px(16.0))
                    .text_color(tokens.ink)
                    .child(text!(t!("kit.menu.new-playlist"))),
            )
            .child(field(&self.input, t!("kit.menu.playlist-name")).id("create-playlist-name"))
            .children(
                self.import_summary
                    .clone()
                    .map(|summary| div().text_size(px(13.)).child(text!(summary))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_muted)
                            .child(text!(if has_server {
                                t!("kit.menu.playlist-source")
                            } else {
                                t!("kit.menu.no-writable-server")
                            })),
                    )
                    .child(source_row)
                    .child(div().text_size(px(13.)).text_color(tokens.ink_muted).child(text!(help))),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .pt_2()
                    .child(
                        button("create-playlist-cancel", t!("kit.menu.cancel"))
                            .ghost()
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        button("create-playlist-submit", t!("kit.menu.create"))
                            .primary()
                            .disabled(!can_create)
                            .on_click(cx.listener(|dialog, _, window, cx| dialog.submit(window, cx))),
                    ),
            )
    }
}

/// Opens a dialog to create a playlist containing `what` on Local or any writable server source.
pub fn open_create_playlist_dialog(what: PlayTarget, ui: UiCx, window: &mut Window, cx: &mut App) {
    open_playlist_creator(None, Some(what), ui, window, cx);
}

/// One destination picker for empty playlists, selected songs and file imports.
/// Imports supply a suggested name and a summary of the matched songs.
pub fn open_playlist_creator(
    import: Option<(String, SharedString)>,
    what: Option<PlayTarget>,
    ui: UiCx,
    window: &mut Window,
    cx: &mut App,
) {
    let input = field_state(t!("kit.menu.playlist-name"), window, cx);
    let import_summary = import.map(|(name, summary)| {
        input.update(cx, |state, cx| state.set_value(name, window, cx));
        summary
    });
    let focus = input.focus_handle(cx);
    let view = cx.new(|cx: &mut Context<CreatePlaylistDialog>| {
        let events = cx.subscribe_in(
            &input,
            window,
            |dialog, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => dialog.submit(window, cx),
                _ => {}
            },
        );
        crate::follow(&ui.engine.slices().sources, cx, |_, _, _| {});
        CreatePlaylistDialog {
            ui,
            what,
            input,
            import_summary,
            selected: Destination::Local,
            _events: events,
        }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.entrance(DialogEntrance::None).child(view.clone())
    });
    focus.focus(window, cx);
}

fn run_origin(origin: Origin, action: MenuAction, ui: &UiCx, window: &mut Window, cx: &mut App) {
    match origin {
        Origin::Collection(what) => dispatch_action(ui, action, what, Start::First),
        Origin::Ids { ids, start } => {
            if ids.is_empty() {
                return;
            }
            let what = PlayTarget::Tracks(ids);
            let start = start.map(|id| Start::Song { id }).unwrap_or(Start::First);
            dispatch_action(ui, action, what, start);
        }
        Origin::Covers(choice) => choice.with_target(ui, window, cx, move |what, ui, _, _| {
            dispatch_action(&ui, action, what, Start::First);
        }),
        Origin::Rows { chosen, start } => chosen.with_target(ui, window, cx, move |what, ui, _, _| {
            dispatch_action(
                &ui,
                action,
                what,
                start.map(|id| Start::Song { id }).unwrap_or(Start::First),
            );
        }),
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
