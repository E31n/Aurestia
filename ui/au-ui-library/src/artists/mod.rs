//! Artists.

mod overview;
mod page;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{IconName, empty_state};
use au_ui_kit::grid::{ArtistSource, CoverGrid};
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement, Render, Styled,
    TestSupportExt as _, Window, div, px, text,
};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Artists, open_list);
    reg.view(RouteKind::Artist, page::open);
}

fn open_list(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| ArtistsView::new(ui, cx)).into()
}

struct ArtistsView {
    ui: UiCx,
}

impl ArtistsView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().library, cx, |_: &mut Self, _, _| {});
        follow(&ui.engine.slices().sources, cx, |_: &mut Self, _, _| {});
        Self { ui }
    }
}

impl Render for ArtistsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = self.ui.engine.slices().library.borrow().artists;
        let page = crate::page::page(window, &tokens).child(crate::page::header(
            t!("library.artists-title"),
            text!(t!("library.artists", count = count)),
            None,
            &tokens,
        ));
        let body = div().flex_1().min_h_0().w_full();
        let body = if crate::tracks::ui::library_is_empty(&self.ui) {
            body.child(crate::tracks::ui::empty_library_state(&self.ui))
        } else if crate::tracks::ui::library_is_arriving(&self.ui) {
            body.child(crate::tracks::ui::arriving_library_state(&self.ui, cx))
        } else if count == 0 {
            body.child(
                div()
                    .id("artists-no-credits")
                    .test_support()
                    .size_full()
                    .child(empty_state(
                        IconName::UserSpeakRounded,
                        t!("library.no-artists-title"),
                        t!("library.no-artists-help"),
                    )),
            )
        } else {
            let grid = CoverGrid::new(ArtistSource::new(), &self.ui);
            body.child(if crate::page::narrow(window) {
                grid.tile_width(px(148.))
            } else {
                grid
            })
        };
        page.child(body)
    }
}
