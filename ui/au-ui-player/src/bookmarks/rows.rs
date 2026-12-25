//! Rows, filters, form and undo for the bookmarks page.

use au_contracts::engine::Bookmark;
use au_ui_kit::controls::{ButtonVariants as _, IconName, Sizable as _, button, chip, field, icon_button, skeleton};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window,
    div, px, text,
};

use super::page::{BookmarksView, Filter, FormMode};

#[derive(Default)]
pub(super) struct FocusPool {
    handles: Vec<FocusHandle>,
}

impl FocusPool {
    pub(super) fn ensure(&mut self, count: usize, cx: &App) {
        if self.handles.len() != count {
            self.handles.resize_with(count, || cx.focus_handle());
        }
    }

    pub(super) fn get(&self, index: usize) -> &FocusHandle {
        &self.handles[index]
    }
}

pub(super) fn format_time(ms: u32) -> String {
    let total = u64::from(ms) / 1000;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let seconds = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub(super) fn loading_rows() -> AnyElement {
    v_flex()
        .w_full()
        .gap_2()
        .children((0..4).map(|_| {
            h_flex()
                .w_full()
                .h(px(56.0))
                .items_center()
                .gap_3()
                .px(px(8.0))
                .child(skeleton(px(220.0), px(14.0)))
                .child(skeleton(px(140.0), px(12.0)))
        }))
        .into_any_element()
}

impl BookmarksView {
    pub(super) fn filters(&self, cx: &mut Context<Self>) -> AnyElement {
        let all_on = self.filter == Filter::All;
        let current_on = self.filter == Filter::Current;
        h_flex()
            .id("bookmarks-filters")
            .test_support()
            .role(Role::Group)
            .aria_label(t!("bookmarks.filter-label"))
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(
                chip("bookmarks-filter-all", t!("bookmarks.filter-all"), all_on)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.set_filter(Filter::All, cx))),
            )
            .child(
                chip("bookmarks-filter-current", t!("bookmarks.filter-current"), current_on)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.set_filter(Filter::Current, cx))),
            )
            .into_any_element()
    }

    pub(super) fn form_view(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let title = if matches!(self.form.as_ref().map(|form| form.mode), Some(FormMode::Add)) {
            t!("bookmarks.form-add-title")
        } else {
            t!("bookmarks.form-edit-title")
        };
        v_flex()
            .id("bookmarks-form")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .p_4()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(id = "bookmarks-form-title", title)),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_end()
                    .gap_3()
                    .child(
                        field(&self.label_input, t!("bookmarks.label-field"))
                            .id("bookmark-label-input")
                            .w(px(280.0)),
                    )
                    .child(
                        field(&self.note_input, t!("bookmarks.note-field"))
                            .id("bookmark-note-input")
                            .w(px(340.0)),
                    )
                    .child(
                        button("bookmarks-form-save", t!("bookmarks.save"))
                            .primary()
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.save_form(cx))),
                    )
                    .child(
                        button("bookmarks-form-cancel", t!("bookmarks.cancel"))
                            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.cancel_form(cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn undo_bar(&self, tokens: &Tokens, cx: &mut Context<Self>) -> Option<AnyElement> {
        let removed = self.last_removed.as_ref()?;
        let label = removed.label.clone();
        let message = t!("bookmarks.deleted", label = label);
        let undo = button("bookmarks-undo", t!("bookmarks.undo"))
            .small()
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.undo_remove(cx)));
        Some(
            h_flex()
                .id("bookmarks-undo-bar")
                .test_support()
                .w_full()
                .flex_shrink_0()
                .items_center()
                .justify_between()
                .gap_3()
                .px_3()
                .py_2()
                .rounded(px(8.0))
                .bg(tokens.surface_raised)
                .border_1()
                .border_color(tokens.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .child(text!(id = "bookmarks-undo-text", message)),
                )
                .child(undo)
                .into_any_element(),
        )
    }

    pub(super) fn row(
        &self,
        mark: &Bookmark,
        focus: FocusHandle,
        tokens: &Tokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = mark.id.0.max(0) as usize;
        let start = format_time(mark.start_ms);
        let range = match mark.end_ms {
            Some(end) => t!("bookmarks.range-span", start = start.clone(), end = format_time(end)).to_string(),
            None => start.clone(),
        };
        let track_title = self
            .titles
            .get(&mark.track)
            .cloned()
            .unwrap_or_else(|| t!("bookmarks.unknown-track", id = mark.track.0).to_string());
        let label = if mark.label.trim().is_empty() {
            t!("bookmarks.default-label", time = start).to_string()
        } else {
            mark.label.clone()
        };
        let meta = format!("{track_title} · {range}");
        let aria = t!("bookmarks.jump", label = label.clone(), time = range).to_string();

        let click_focus = focus.clone();
        let check_focus = focus.clone();
        let click_mark = mark.clone();
        let key_mark = mark.clone();
        let edit_mark = mark.clone();
        let delete_mark = mark.clone();

        let mut lines = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(2.0))
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(14.0))
                    .child(text!(id = ("bookmark-label", key), label)),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = ("bookmark-meta", key), meta)),
            );
        if !mark.note.trim().is_empty() {
            lines = lines.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_subtle)
                    .child(text!(id = ("bookmark-note", key), mark.note.clone())),
            );
        }

        let edit = icon_button(("bookmark-edit", key), IconName::Pen, t!("bookmarks.edit")).on_click(cx.listener(
            move |view, _: &ClickEvent, window, cx| {
                view.begin_edit(&edit_mark, window, cx);
            },
        ));
        let edit_wrap = div()
            .id(("bookmark-edit-wrap", key))
            .test_support()
            .flex_shrink_0()
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(edit);
        let delete = icon_button(
            ("bookmark-delete", key),
            IconName::TrashBinTrash,
            t!("bookmarks.delete"),
        )
        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| view.remove(&delete_mark, cx)));
        let delete_wrap = div()
            .id(("bookmark-delete-wrap", key))
            .test_support()
            .flex_shrink_0()
            .on_click(|_: &ClickEvent, _, cx| cx.stop_propagation())
            .child(delete);

        let mut row = h_flex()
            .id(("bookmark-row", key))
            .test_support()
            .relative()
            .role(Role::Button)
            .aria_label(SharedString::from(aria))
            .track_focus(&focus)
            .tab_index(0)
            .w_full()
            .min_h(px(56.0))
            .px(px(8.0))
            .py(px(6.0))
            .gap_3()
            .items_center()
            .rounded(px(8.0))
            .hover(|style| style.bg(tokens.surface))
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                window.focus(&click_focus, cx);
                view.jump(&click_mark, cx);
            }))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let key = event.keystroke.key.as_str();
                let space = key == "space" || key == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if key == "enter" || space {
                    view.jump(&key_mark, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(lines)
            .child(edit_wrap)
            .child(delete_wrap);
        if check_focus.is_focused(window) && window.last_input_was_keyboard() {
            row = row.focus_ring_style(window, cx);
        }
        row.into_any_element()
    }
}
