//! Albums.

mod list;
mod page;
mod tools;
mod view;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::{Registry, UiCx};
use gpui_kit::{AnyView, App, AppContext as _, Window};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Albums, open_list);
    reg.view(RouteKind::Album, page::open);
}

fn open_list(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| view::AlbumsView::new(ui, cx)).into()
}
