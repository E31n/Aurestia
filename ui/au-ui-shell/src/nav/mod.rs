//! Going from page to page.

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{IconName, Registry, UiCx, t};
use gpui_kit::App;
use gpui_kit::SharedString;

/// The places of the rail, in their order.
pub(crate) const RAIL: [(RouteKind, IconName); 8] = [
    (RouteKind::Home, IconName::HomeSmile),
    (RouteKind::Tracks, IconName::MusicLibrary2),
    (RouteKind::Playlists, IconName::Playlist2),
    (RouteKind::Search, IconName::Search),
    (RouteKind::Mixes, IconName::StarsMinimalistic),
    (RouteKind::Downloads, IconName::CloudDownload),
    (RouteKind::Sources, IconName::Server),
    (RouteKind::Settings, IconName::Settings),
];

/// A route without an album, artist, playlist or text behind it.
pub(crate) fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

/// What the rail calls a place. The library opens with its songs.
pub(crate) fn rail_label(kind: RouteKind) -> SharedString {
    match kind {
        RouteKind::Tracks => t!("shell.nav-library"),
        _ => title(kind),
    }
}

/// The place of the rail that a page belongs to.
pub(crate) fn rail_place(kind: RouteKind) -> RouteKind {
    match kind {
        RouteKind::Albums
        | RouteKind::Album
        | RouteKind::Artists
        | RouteKind::Artist
        | RouteKind::Folders
        | RouteKind::Recent
        | RouteKind::Bookmarks => RouteKind::Tracks,
        RouteKind::Playlist => RouteKind::Playlists,
        _ => kind,
    }
}

/// The name of a page in the title bar.
pub(crate) fn title(kind: RouteKind) -> SharedString {
    match kind {
        RouteKind::Home => t!("shell.nav-lobby"),
        RouteKind::Player => t!("shell.page-player"),
        RouteKind::Lyrics => t!("shell.page-lyrics"),
        RouteKind::Queue => t!("shell.page-queue"),
        RouteKind::Visualizer => t!("shell.page-visualizer"),
        RouteKind::Sound => t!("shell.page-sound"),
        RouteKind::Ambient => t!("shell.page-ambient"),
        RouteKind::Tracks => t!("shell.page-tracks"),
        RouteKind::Albums => t!("shell.page-albums"),
        RouteKind::Album => t!("shell.page-album"),
        RouteKind::Artists => t!("shell.page-artists"),
        RouteKind::Artist => t!("shell.page-artist"),
        RouteKind::Playlists => t!("shell.nav-playlists"),
        RouteKind::Playlist => t!("shell.page-playlist"),
        RouteKind::Folders => t!("shell.page-folders"),
        RouteKind::Search => t!("shell.nav-search"),
        RouteKind::Recent => t!("shell.page-recent"),
        RouteKind::Mixes => t!("shell.nav-mixes"),
        RouteKind::Bookmarks => t!("shell.page-bookmarks"),
        RouteKind::Downloads => t!("shell.nav-downloads"),
        RouteKind::Sources => t!("shell.nav-sources"),
        RouteKind::Stats => t!("shell.page-stats"),
        RouteKind::Settings => t!("shell.page-settings"),
        RouteKind::Customise => t!("shell.page-customise"),
        RouteKind::WidgetBuilder => t!("shell.page-widget-builder"),
        RouteKind::Onboarding => t!("shell.page-onboarding"),
        RouteKind::Connect => t!("shell.page-connect"),
        _ => t!("shell.app-title"),
    }
}

/// The way back and the way forward again. The kit's [`au_ui_kit::Nav`] only goes back, so what was left
/// behind is kept here until another page is opened.
#[derive(Default)]
pub(crate) struct Trail {
    ahead: Vec<Route>,
    /// The next change of the history is ours and must not clear `ahead`.
    own: bool,
}

impl Trail {
    /// One page back. Returns whether there was a page to go back to.
    pub(crate) fn back(&mut self, ui: &UiCx, cx: &mut App) -> bool {
        if !ui.nav.can_go_back(cx) {
            return false;
        }
        self.ahead.push(ui.nav.current(cx));
        self.own = true;
        ui.nav.back(cx);
        true
    }

    /// One page forward again. Returns whether there was one.
    pub(crate) fn forward(&mut self, ui: &UiCx, cx: &mut App) -> bool {
        let Some(route) = self.ahead.pop() else {
            return false;
        };
        self.own = true;
        ui.nav.go(route, cx);
        true
    }

    pub(crate) fn can_go_forward(&self) -> bool {
        !self.ahead.is_empty()
    }

    /// Called when the history changed. A page that was opened by anything but us clears the way forward.
    pub(crate) fn moved(&mut self) {
        if self.own {
            self.own = false;
        } else {
            self.ahead.clear();
        }
    }
}

pub fn register(_: &mut Registry) {}
