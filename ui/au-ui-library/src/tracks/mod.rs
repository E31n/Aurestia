//! Songs.

mod filter;
pub(crate) mod ui;

use au_contracts::engine::TrackFilter;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::track_list::{Column, TrackList, TrackSource};
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
};

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Tracks, open);
}

fn open(_route: Route, ui: UiCx, _window: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| TracksView::new(ui, cx)).into()
}

pub(super) struct TracksView {
    ui: UiCx,
    filter: TrackFilter,
}

impl TracksView {
    fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        follow(&ui.engine.slices().library, cx, |_: &mut Self, _, _| {});
        follow(&ui.engine.slices().sources, cx, |_: &mut Self, _, _| {});
        Self {
            ui,
            filter: TrackFilter::All,
        }
    }

    pub(super) fn set_filter(&mut self, filter: TrackFilter, cx: &mut Context<Self>) {
        if self.filter == filter {
            return;
        }
        self.filter = filter;
        cx.notify();
    }
}

impl Render for TracksView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = self.ui.engine.slices().library.borrow().tracks;
        let empty = ui::library_is_empty(&self.ui);
        let arriving = !empty && ui::library_is_arriving(&self.ui);
        let mut page = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_6()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink);
        if empty || arriving {
            page = page.child(ui::page_header(
                t!("library.songs-title"),
                t!("kit.songs", count = count),
            ));
        } else {
            let subtitle: Option<SharedString> =
                (self.filter == TrackFilter::All).then(|| t!("kit.songs", count = count));
            let filter_button = filter::tracks_filter_button(&self.ui, &self.filter, cx.entity().downgrade(), cx);
            page = page.child(ui::page_header_with_tools(
                t!("library.songs-title"),
                subtitle,
                filter_button,
            ));
        }
        if empty {
            page = page.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(ui::empty_library_state(&self.ui)),
            );
        } else if arriving {
            page = page.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(ui::arriving_library_state(&self.ui, cx)),
            );
        } else {
            let list = TrackList::new(
                TrackSource::new(filter::source_name(&self.filter), self.filter.clone()),
                Column::ALL.to_vec(),
                &self.ui,
            )
            .layout("tracks");
            page = page.child(div().flex_1().min_h_0().w_full().child(list));
        }
        page
    }
}
