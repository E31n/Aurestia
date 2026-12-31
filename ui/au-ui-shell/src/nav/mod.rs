//! Going from page to page.

use std::cell::Cell;
use std::rc::Rc;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::motion::{Preset, Reveal};
use au_ui_kit::{IconName, Registry, UiCx, t};
use gpui_kit::{App, SharedString, Window};

/// The places of the rail, in their order.
pub(crate) const RAIL: [(RouteKind, IconName); 9] = [
    (RouteKind::Home, IconName::HomeSmile),
    (RouteKind::Tracks, IconName::MusicNote),
    (RouteKind::Albums, IconName::Vinyl),
    (RouteKind::Artists, IconName::UserSpeakRounded),
    (RouteKind::Playlists, IconName::Playlist2),
    (RouteKind::Search, IconName::Search),
    (RouteKind::Mixes, IconName::MagicWand2),
    (RouteKind::Downloads, IconName::Download),
    (RouteKind::Sources, IconName::Server),
];

/// A route without an album, artist, playlist or text behind it.
pub(crate) fn route(kind: RouteKind) -> Route {
    Route {
        kind,
        id: None,
        text: None,
    }
}

/// A utility button closes the page it opened by returning to the actual
/// history entry, including the original album, query and scroll position.
pub(crate) fn toggle(ui: &UiCx, kind: RouteKind, cx: &mut App) {
    if ui.nav.current(cx).kind == kind {
        ui.nav.back(cx);
    } else {
        ui.nav.go(route(kind), cx);
    }
}

/// The place of the rail that a page belongs to.
pub(crate) fn rail_place(kind: RouteKind) -> RouteKind {
    match kind {
        RouteKind::Album => RouteKind::Albums,
        RouteKind::Artist => RouteKind::Artists,
        RouteKind::Folders | RouteKind::Recent | RouteKind::Bookmarks => RouteKind::Tracks,
        RouteKind::Playlist => RouteKind::Playlists,
        _ => kind,
    }
}

/// The name of a page in the title bar and navigation.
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

#[derive(Default)]
pub(crate) struct PageMotion {
    reveal: Reveal,
    offset: (f32, f32),
}

impl PageMotion {
    pub(crate) fn visit(&mut self, previous: Option<&Route>, route: &Route, ui: &UiCx, cx: &mut App) {
        // Back restores a visit. Following the same link again creates a fresh one.
        let visited: Rc<Cell<bool>> = ui.nav.keep("shell-visited", cx);
        let back = visited.replace(true);
        let Some(previous) = previous else { return };
        self.reveal.advance();
        self.offset = match (previous.kind, route.kind) {
            (_, RouteKind::Player) => (0.0, 28.0),
            (RouteKind::Player, _) => (0.0, -14.0),
            // The rail's destinations are peers. Only navigation within a section
            // or to a detail page suggests a horizontal direction.
            (from, to)
                if rail_place(from) != rail_place(to)
                    && (to == RouteKind::Settings || RAIL.iter().any(|&(kind, _)| kind == to)) =>
            {
                (0.0, 0.0)
            }
            _ => (if back { -22.0 } else { 22.0 }, 0.0),
        };
    }

    pub(crate) fn sample(&mut self, travel: bool, window: &mut Window, cx: &mut App) -> (f32, f32, f32) {
        let left = self.reveal.remaining("shell-page", Preset::Smooth, travel, window, cx);
        // A peer visit is a pure dissolve. Keep more contrast during a slide
        // so text stays readable and the last few pixels settle at full ink.
        let opacity = if self.offset == (0.0, 0.0) {
            1.0 - 0.42 * left
        } else {
            1.0 - 0.35 * left * left
        };
        (self.offset.0 * left, self.offset.1 * left, opacity)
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
