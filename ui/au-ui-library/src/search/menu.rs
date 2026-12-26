//! The menu of a live result the library does not have yet. It does what a song menu does, with `PlayTarget::Remote`.

use au_contracts::engine::{
    DownloadIntent, Intent, LibraryIntent, PlayTarget, PlaylistIntent, Query, QueryResult, QueueIntent, Start,
};
use au_contracts::ids::SourceId;
use au_contracts::model::Playlist;
use au_contracts::provider::RemoteTrack;
use au_ui_kit::controls::{IconName, PopupMenu, PopupMenuItem, menu_submenu, popup_menu, track_menu_item};
use au_ui_kit::track_list::{open_create_playlist_dialog, playlist_menu_label};
use au_ui_kit::{UiCx, t};
use gpui_kit::{Context, SharedString, Window};

/// Adds the actions of a remote song: play, queue it, like it, add it to a playlist or download it.
pub(super) fn remote_menu(
    mut menu: PopupMenu,
    source: SourceId,
    track: RemoteTrack,
    ui: &UiCx,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let what = PlayTarget::Remote {
        source,
        items: vec![track],
    };
    menu = popup_menu(menu, window)
        .item(entry(
            t!("kit.menu.play"),
            IconName::Play,
            &what,
            ui,
            RemoteAction::Play,
        ))
        .item(entry(
            t!("kit.menu.play-next"),
            IconName::ListArrowUp,
            &what,
            ui,
            RemoteAction::PlayNext,
        ))
        .item(entry(
            t!("kit.menu.add-to-queue"),
            IconName::ListArrowDown,
            &what,
            ui,
            RemoteAction::Append,
        ))
        .separator()
        .item(entry(
            t!("kit.menu.like"),
            IconName::Heart,
            &what,
            ui,
            RemoteAction::Like,
        ));

    let submenu_what = what.clone();
    let submenu_ui = ui.clone();
    let submenu = PopupMenu::build(window, cx, move |submenu, window, cx| {
        let submenu = popup_menu(submenu, window);
        let what = submenu_what.clone();
        let ui = submenu_ui.clone();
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
                        playlist_entries(popup_menu(menu, window), playlists, what, ui)
                    });
                });
            });
        })
        .detach();
        waiting
    });
    menu = menu.item(menu_submenu(
        t!("kit.menu.add-to-playlist"),
        IconName::ListPlus,
        submenu,
    ));

    menu.separator().item(entry(
        t!("kit.menu.download"),
        IconName::CloudDownload,
        &what,
        ui,
        RemoteAction::Download,
    ))
}

#[derive(Clone, Copy)]
enum RemoteAction {
    Play,
    PlayNext,
    Append,
    Like,
    Download,
}

fn entry(
    label: impl Into<SharedString>,
    icon: IconName,
    what: &PlayTarget,
    ui: &UiCx,
    action: RemoteAction,
) -> PopupMenuItem {
    let what: PlayTarget = what.clone();
    let ui: UiCx = ui.clone();
    track_menu_item(label, icon, move |_, _| run(action, &what, &ui))
}

fn run(action: RemoteAction, what: &PlayTarget, ui: &UiCx) {
    let intent = match action {
        RemoteAction::Play => Intent::Queue(QueueIntent::Play {
            what: what.clone(),
            start: Start::First,
            shuffle: None,
        }),
        RemoteAction::PlayNext => Intent::Queue(QueueIntent::PlayNext { what: what.clone() }),
        RemoteAction::Append => Intent::Queue(QueueIntent::Append { what: what.clone() }),
        RemoteAction::Like => Intent::Library(LibraryIntent::SetLiked {
            what: what.clone(),
            on: true,
        }),
        RemoteAction::Download => {
            let quality = ui.engine.slices().settings.borrow().downloads_quality();
            Intent::Download(DownloadIntent::Add {
                what: what.clone(),
                quality,
            })
        }
    };
    ui.engine.dispatch(intent);
}

fn playlist_entries(mut menu: PopupMenu, playlists: Vec<Playlist>, what: PlayTarget, ui: UiCx) -> PopupMenu {
    let create_what = what.clone();
    let create_ui = ui.clone();
    menu = menu.item(track_menu_item(
        t!("kit.menu.new-playlist"),
        IconName::Add,
        move |window, cx| {
            open_create_playlist_dialog(create_what.clone(), create_ui.clone(), window, cx);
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
        let what = what.clone();
        let label = playlist_menu_label(&playlist, &ui);
        let ui = ui.clone();
        menu = menu.item(track_menu_item(label, IconName::Playlist2, move |_, _| {
            ui.engine
                .dispatch(Intent::Playlist(PlaylistIntent::Add { id, what: what.clone() }));
        }));
    }
    menu
}
