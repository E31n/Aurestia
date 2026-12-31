//! Songs.

pub(crate) mod detail;
mod filter;
pub(crate) mod ui;

use au_contracts::engine::TrackFilter;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::track_list::{Column, TrackList, TrackSource};
use au_ui_kit::{Registry, Tokens, UiCx, follow, t};
use gpui_kit::component::h_flex;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, text,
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

/// Keep the desktop column widths and sort order intact across window resizes.
/// The kit puts the artist below the title when there is no artist column.
pub(crate) fn song_list(ui: &UiCx, name: String, filter: TrackFilter, layout: &str, narrow: bool) -> TrackList {
    if narrow {
        TrackList::new(
            TrackSource::new(format!("{name}-narrow"), filter),
            vec![Column::Title, Column::Duration, Column::Like],
            ui,
        )
        .layout(format!("{layout}-narrow"))
    } else {
        TrackList::new(TrackSource::new(name, filter), Column::ALL.to_vec(), ui).layout(layout)
    }
}

impl Render for TracksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let count = self.ui.engine.slices().library.borrow().tracks;
        let empty = ui::library_is_empty(&self.ui);
        let arriving = !empty && ui::library_is_arriving(&self.ui);
        let page = crate::page::page(window, &tokens);
        let subtitle = if self.filter == TrackFilter::All || empty || arriving {
            t!("kit.songs", count = count)
        } else {
            SharedString::default()
        };
        let header = move |tools| crate::page::header(t!("library.songs-title"), text!(subtitle), tools, &tokens);
        if empty || arriving {
            let state = if empty {
                ui::empty_library_state(&self.ui).into_any_element()
            } else {
                ui::arriving_library_state(&self.ui, cx).into_any_element()
            };
            return page
                .child(header(None))
                .child(div().flex_1().min_h_0().w_full().child(state));
        }

        let filter =
            filter::tracks_filter_button(&self.ui, &self.filter, cx.entity().downgrade(), cx).into_any_element();
        let list = song_list(
            &self.ui,
            filter::source_name(&self.filter),
            self.filter.clone(),
            "tracks",
            crate::page::narrow(window),
        )
        .selection_column()
        .hidden_by_default([Column::Rating, Column::Plays, Column::Added])
        .with_header(move |controls| {
            let tools = h_flex()
                .max_w_full()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(filter)
                .children(controls);
            header(Some(tools.into_any_element())).mb_4().into_any_element()
        });
        page.child(list)
    }
}
