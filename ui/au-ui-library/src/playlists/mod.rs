//! Playlists and liked songs.

mod common;
mod detail;
mod drag;
mod header;
mod liked;
mod list;
mod list_rows;
mod logic;
pub mod m3u;
mod row_actions;
mod row_menu;
mod rows;
mod share;
mod sources;

use au_contracts::ids::PlaylistId;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyView, App, Window};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Playlists, list::open);
    reg.view(RouteKind::Playlist, open_playlist);
}

fn open_playlist(route: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    match route.id {
        Some(id) => detail::open(PlaylistId(id), ui, window, cx),
        None => liked::open(route, ui, window, cx),
    }
}
