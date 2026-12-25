//! The search field and the sections of results, drawn as one virtual list.

use std::ops::Range;

use au_ui_kit::controls::{empty_state, field, skeleton};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render,
    Styled, TestSupportExt as _, Window, div, px, text, uniform_list,
};

use super::SearchView;
use super::model::Row;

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
            };
            out.push(element);
        }
        out
    }
}

impl Render for SearchView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let search_field = field(&self.input, t!("find.search-label")).id("search-input").w_full();
        let header = h_flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(tokens.border)
            .bg(tokens.surface)
            .child(div().flex_1().min_w_0().child(search_field));
        let body = if self.text.trim().is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state(
                    IconName::Search,
                    t!("find.search-empty-title"),
                    t!("find.search-empty-help"),
                ))
                .into_any_element()
        } else if self.rows.is_empty() {
            div()
                .size_full()
                .p_4()
                .child(v_flex().gap_3().children((0..6).map(|_| skeleton(px(240.0), px(14.0)))))
                .into_any_element()
        } else {
            self.results(window, cx)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .text_size(px(14.0))
            .child(header)
            .child(div().flex_1().min_h_0().relative().child(body))
    }
}
