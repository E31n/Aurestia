//! The search field and the sections of results, drawn as one virtual list.

use std::ops::Range;

use au_ui_kit::controls::{Sizable as _, empty_state, field, skeleton};
use au_ui_kit::{IconName, Tokens, t, top_field};
use gpui_kit::component::{Icon, Size, ThemeStyled as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _,
    Window, div, px, text, uniform_list,
};

use super::SearchView;
use super::idle::add_source;
use super::model::{ItemKey, Row};

/// Of every row, whatever is in it: the list is a uniform one.
pub(super) const ROW_HEIGHT: f32 = 52.0;
pub(super) const COVER_SIZE: f32 = 38.0;

impl SearchView {
    fn results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let count = self.rows.len();
        let list = uniform_list(
            "search-results",
            count,
            cx.processor(
                move |view: &mut SearchView,
                      range: Range<usize>,
                      _window: &mut Window,
                      cx: &mut Context<SearchView>| view.render_rows(range, cx),
            ),
        )
        .size_full()
        .track_scroll(&self.scroll);
        let mut outer = div()
            .id("search-result-list")
            .test_support()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let handled = match event.keystroke.key.as_str() {
                    "down" => view.move_selection(1, cx),
                    "up" => view.move_selection(-1, cx),
                    "enter" if !event.is_held => view.activate_selected(cx),
                    _ => false,
                };
                if handled {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(list);
        if self.focus.is_focused(window) && window.last_input_was_keyboard() {
            outer = outer.focus_ring_style(window, cx);
        }
        outer.into_any_element()
    }

    pub(super) fn render_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        let rows = self.rows.clone();
        let mut out = Vec::with_capacity(range.len());
        for index in range {
            let Some(row) = rows.get(index) else {
                continue;
            };
            let element = match row {
                Row::Header(title) => div()
                    .h(px(ROW_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(id = ("search-header", index), title.clone()))
                    .into_any_element(),
                Row::Note { text: message, error } => div()
                    .h(px(ROW_HEIGHT))
                    .px_3()
                    .flex()
                    .items_center()
                    .text_size(px(13.0))
                    .text_color(if *error { tokens.danger } else { tokens.ink_muted })
                    .child(text!(id = ("search-status", index), message.clone()))
                    .into_any_element(),
                Row::Item(item) => self.item_element(item, rows.clone(), &tokens, cx),
                Row::ShowAll { key, count } => self.show_all_element(key, *count, &tokens, cx),
                Row::Skeleton(label) => skeleton_element(index, label.clone()),
            };
            out.push(element);
        }
        out
    }

    fn show_all_element(&self, key: &ItemKey, count: usize, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let selected = self.selected.as_ref() == Some(key);
        let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        let label = t!("find.show-all", count = count);
        let chosen = key.clone();
        let show = cx.listener(
            move |view: &mut SearchView, _: &ClickEvent, window: &mut Window, cx: &mut Context<SearchView>| {
                window.focus(&view.focus, cx);
                view.activate(&chosen, cx);
            },
        );
        div()
            .id(key.element_id())
            .test_support()
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_selected(selected)
            .h(px(ROW_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap_1()
            // Below the titles: the padding of a row, its cover and the gap after that.
            .when(rtl, |this| this.pr(px(24. + COVER_SIZE)).pl_3())
            .when(!rtl, |this| this.pl(px(24. + COVER_SIZE)).pr_3())
            .text_size(px(13.0))
            .text_color(tokens.ink_muted)
            .hover(|style| if selected { style } else { style.bg(tokens.hover) })
            .when(selected, |this| this.bg(tokens.selection))
            .child(label)
            .child(
                Icon::new(if rtl {
                    IconName::AltArrowLeft
                } else {
                    IconName::AltArrowRight
                })
                .with_size(Size::Size(px(14.0))),
            )
            .on_click(show)
            .into_any_element()
    }

    /// Nobody has anything. What went wrong on the way stays above it.
    fn nothing(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let notes = self.render_rows(0..self.rows.len(), cx);
        let state = empty_state(
            IconName::Search,
            t!("find.nothing-title", text = self.requested.clone()),
            t!("find.nothing-help"),
        )
        .action(add_source(&self.ui));
        v_flex()
            .size_full()
            .children(notes)
            .child(div().flex_1().min_h_0().child(state))
            .into_any_element()
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        // One search box is enough: usually it is the one in the title bar.
        let own_field = (!top_field::hosted(cx)).then(|| {
            let glass = Icon::new(IconName::Search)
                .with_size(Size::Size(px(16.0)))
                .text_color(tokens.ink_subtle);
            field(&self.input, t!("find.search-label"))
                .id("search-input")
                .prefix(glass)
                .quiet()
                .w_full()
        });
        let empty = self.text.trim().is_empty();
        let detail = if empty {
            let count = self.ui.engine.slices().library.borrow().tracks;
            text!(t!("kit.songs", count = count)).into_any_element()
        } else {
            self.filter_bar(cx)
        };
        let header = crate::page::header(t!("find.search-label"), detail, None, &tokens);
        let body = if empty {
            self.idle(cx)
        } else if self.nothing_found() {
            self.nothing(cx)
        } else {
            self.results(window, cx)
        };
        crate::page::page(window, &tokens)
            .text_size(px(14.0))
            .child(header)
            .children(own_field)
            .child(div().flex_1().min_h_0().relative().child(body))
    }
}

/// As high as a result, with bars where its cover and its two lines will be.
fn skeleton_element(index: usize, label: Option<SharedString>) -> AnyElement {
    let bars = div()
        .h(px(ROW_HEIGHT))
        .px_3()
        .flex()
        .items_center()
        .gap_3()
        .child(skeleton(px(COVER_SIZE), px(COVER_SIZE)))
        .child(
            v_flex()
                .gap_1p5()
                .child(skeleton(px(180.0), px(10.0)))
                .child(skeleton(px(110.0), px(8.0))),
        );
    match label {
        Some(label) => bars
            .id(("search-loading", index))
            .role(Role::Status)
            .aria_label(label)
            .into_any_element(),
        None => bars.into_any_element(),
    }
}
