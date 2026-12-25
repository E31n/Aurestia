//! The Albums screen: header with quiet sort, filter and layout tools, and either a grid or a virtual list.

use au_contracts::engine::{AlbumFilter, AlbumSort};
use au_ui_kit::controls::{ButtonVariants as _, IconName, button, empty_state};
use au_ui_kit::grid::{AlbumSource, CoverGrid};
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString, Styled as _, Window, div,
};

use super::list::AlbumList;
use super::tools::{AlbumsLayout, AlbumsPrefs, albums_tools, load_prefs, save_prefs};

pub(super) struct AlbumsView {
    ui: UiCx,
    prefs: AlbumsPrefs,
    filtered_total: Option<u32>,
    query_gen: u64,
    revision: u64,
    list: Option<Entity<AlbumList>>,
}

impl AlbumsView {
    pub(super) fn new(ui: UiCx, cx: &mut Context<Self>) -> Self {
        let prefs = load_prefs(&ui);
        let revision = ui.engine.slices().library.borrow().revision;
        follow(&ui.engine.slices().library, cx, |view: &mut Self, slice, cx| {
            if slice.revision != view.revision {
                view.revision = slice.revision;
                // Re-mount the view when an empty filter might now have matches.
                if view.filtered_total == Some(0) {
                    view.filtered_total = None;
                    view.list = None;
                }
                cx.notify();
            }
        });
        follow(&ui.engine.slices().sources, cx, |_: &mut Self, _, _| {});
        follow(&ui.engine.slices().settings, cx, |view: &mut Self, _, cx| {
            let loaded = load_prefs(&view.ui);
            if loaded != view.prefs {
                let query_changed = loaded.filter != view.prefs.filter || loaded.sort != view.prefs.sort;
                view.prefs = loaded;
                if query_changed {
                    view.reset_query(cx);
                } else {
                    if view.prefs.layout != AlbumsLayout::List {
                        view.list = None;
                    }
                    cx.notify();
                }
            }
        });
        Self {
            ui,
            prefs,
            filtered_total: None,
            query_gen: 0,
            revision,
            list: None,
        }
    }

    pub(super) fn set_sort(&mut self, sort: AlbumSort, cx: &mut Context<Self>) {
        if self.prefs.sort == sort {
            return;
        }
        self.prefs.sort = sort;
        save_prefs(&self.ui, &self.prefs);
        self.reset_query(cx);
    }

    pub(super) fn set_filter(&mut self, filter: AlbumFilter, cx: &mut Context<Self>) {
        if self.prefs.filter == filter {
            return;
        }
        self.prefs.filter = filter;
        save_prefs(&self.ui, &self.prefs);
        self.reset_query(cx);
    }

    pub(super) fn set_layout(&mut self, layout: AlbumsLayout, cx: &mut Context<Self>) {
        if self.prefs.layout == layout {
            return;
        }
        self.prefs.layout = layout;
        if layout != AlbumsLayout::List {
            self.list = None;
        }
        save_prefs(&self.ui, &self.prefs);
        cx.notify();
    }

    fn reset_query(&mut self, cx: &mut Context<Self>) {
        self.query_gen += 1;
        self.filtered_total = None;
        let query_gen = self.query_gen;
        let filter = self.prefs.filter.clone();
        let sort = self.prefs.sort;
        if let Some(list) = &self.list {
            list.update(cx, |list, cx| list.set_query(filter, sort, query_gen, cx));
        }
        cx.notify();
    }

    fn on_total(&mut self, query_gen: u64, total: u32, cx: &mut Context<Self>) {
        if query_gen != self.query_gen || self.filtered_total == Some(total) {
            return;
        }
        self.filtered_total = Some(total);
        if total == 0 && self.prefs.filter != AlbumFilter::All {
            self.list = None;
        }
        cx.notify();
    }

    fn ensure_list(&mut self, cx: &mut Context<Self>) -> Entity<AlbumList> {
        if let Some(list) = &self.list {
            return list.clone();
        }
        let ui = self.ui.clone();
        let filter = self.prefs.filter.clone();
        let sort = self.prefs.sort;
        let query_gen = self.query_gen;
        let weak = cx.entity().downgrade();
        let list = cx.new(|cx| {
            AlbumList::new(
                ui,
                filter,
                sort,
                query_gen,
                move |query_gen, total, cx| {
                    let _ = weak.update(cx, |view, cx| view.on_total(query_gen, total, cx));
                },
                cx,
            )
        });
        self.list = Some(list.clone());
        list
    }
}

impl Render for AlbumsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let empty = crate::tracks::ui::library_is_empty(&self.ui);
        let arriving = !empty && crate::tracks::ui::library_is_arriving(&self.ui);
        let is_filtered = self.prefs.filter != AlbumFilter::All;

        let subtitle: Option<SharedString> = if empty || arriving || !is_filtered {
            let count = self
                .filtered_total
                .unwrap_or_else(|| self.ui.engine.slices().library.borrow().albums);
            Some(t!("kit.albums", count = count))
        } else {
            self.filtered_total.map(|count| t!("kit.albums", count = count))
        };

        let mut page = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_6()
            .p_6()
            .bg(tokens.background)
            .text_color(tokens.ink);

        if empty || arriving {
            page = page.child(crate::tracks::ui::page_header(
                t!("library.albums-title"),
                subtitle.unwrap_or_default(),
            ));
        } else {
            let tools = albums_tools(&self.ui, &self.prefs, cx.entity().downgrade(), cx);
            page = page.child(crate::tracks::ui::page_header_with_tools(
                t!("library.albums-title"),
                subtitle,
                tools,
            ));
        }

        if empty {
            page = page.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(crate::tracks::ui::empty_library_state(&self.ui)),
            );
        } else if arriving {
            page = page.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(crate::tracks::ui::arriving_library_state(&self.ui, cx)),
            );
        } else if is_filtered && self.filtered_total == Some(0) {
            let weak = cx.entity().downgrade();
            page = page.child(
                div().flex_1().min_h_0().w_full().child(
                    empty_state(
                        IconName::Filter,
                        t!("library.albums-filter-empty-title"),
                        t!("library.albums-filter-empty-help"),
                    )
                    .action(
                        button("albums-show-all", t!("library.albums-show-all"))
                            .primary()
                            .on_click(move |_, _, cx| {
                                let _ = weak.update(cx, |view, cx| view.set_filter(AlbumFilter::All, cx));
                            }),
                    ),
                ),
            );
        } else if self.prefs.layout == AlbumsLayout::List {
            let list = self.ensure_list(cx);
            page = page.child(div().flex_1().min_h_0().w_full().child(list));
        } else {
            let weak = cx.entity().downgrade();
            let query_gen = self.query_gen;
            let grid = CoverGrid::new(
                AlbumSource::new(self.prefs.filter.clone()).sort(self.prefs.sort),
                &self.ui,
            )
            .on_total(move |total, cx| {
                let _ = weak.update(cx, |view, cx| view.on_total(query_gen, total, cx));
            });
            page = page.child(div().flex_1().min_h_0().w_full().child(grid));
        }
        page
    }
}
