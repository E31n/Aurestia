//! Albums.

mod page;

use au_contracts::engine::AlbumFilter;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::grid::{AlbumSource, CoverGrid};
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::{AnyView, App, AppContext as _, Context, IntoElement, ParentElement, Render, Styled, Window, div};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Albums, open_list);
    reg.view(RouteKind::Album, page::open);
}

fn open_list(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| AlbumsView::new(ui, cx)).into()
}

struct AlbumsView {
    ui: UiCx,
}

impl AlbumsView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().library, cx, |_: &mut Self, _, _| {});
        follow(&ui.engine.slices().sources, cx, |_: &mut Self, _, _| {});
        Self { ui }
    }
}

impl Render for AlbumsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = self.ui.engine.slices().library.borrow().albums;
        let empty = crate::tracks::ui::library_is_empty(&self.ui);
        let mut page = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_6()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .child(crate::tracks::ui::page_header(
                t!("library.albums-title"),
                t!("kit.albums", count = count),
            ));
        if empty {
            page = page.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(crate::tracks::ui::empty_library_state(&self.ui)),
            );
        } else if crate::tracks::ui::library_is_arriving(&self.ui) {
            page = page.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(crate::tracks::ui::arriving_library_state(&self.ui, cx)),
            );
        } else {
            let grid = CoverGrid::new(AlbumSource::new(AlbumFilter::All), &self.ui);
            page = page.child(div().flex_1().min_h_0().w_full().child(grid));
        }
        page
    }
}
