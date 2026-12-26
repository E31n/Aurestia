//! A folder's breadcrumbs, its subfolders and the songs directly in it.

use std::ops::Range;

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconName, Selectable as _, Sizable as _, button, empty_state, icon_button,
    skeleton,
};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{Icon, ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
    Render, Styled, TestSupportExt as _, Window, div, px, text, uniform_list,
};

use super::FolderView;
use super::ROW_HEIGHT;
use crate::search::error_text;

impl Render for FolderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let header = self.header(&tokens, cx);
        let content = self.content(&tokens, window, cx);
        crate::page::page(window, &tokens)
            .text_size(px(14.0))
            .child(header)
            .child(div().flex_1().min_h_0().relative().child(content))
    }
}

impl FolderView {
    fn header(&self, tokens: &Tokens, cx: &mut Context<Self>) -> Div {
        let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        let back = icon_button(
            "folder-back",
            if rtl { IconName::ArrowRight } else { IconName::ArrowLeft },
            t!("find.folder-back"),
        )
        .disabled(self.at == 0)
        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.go_back(cx)));
        let forward = icon_button(
            "folder-forward",
            if rtl { IconName::ArrowLeft } else { IconName::ArrowRight },
            t!("find.folder-forward"),
        )
        .disabled(self.at + 1 >= self.history.len())
        .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.go_forward(cx)));
        let crumbs = self.crumbs();
        let last = crumbs.len().saturating_sub(1);
        let mut trail = h_flex().min_w_0().items_center().gap_1().overflow_hidden();
        for (index, (label, path)) in crumbs.into_iter().enumerate() {
            if index > 0 {
                trail = trail.child(
                    Icon::new(if rtl {
                        IconName::AltArrowLeft
                    } else {
                        IconName::AltArrowRight
                    })
                    .with_size(gpui_kit::component::Size::Size(px(12.0)))
                    .text_color(tokens.ink_subtle),
                );
            }
            let click = cx.listener(move |view: &mut FolderView, _: &ClickEvent, _, cx| {
                view.navigate(path.clone(), cx);
            });
            let mut crumb = button(("crumb", index), label).ghost().on_click(click);
            if index == last {
                crumb = crumb.selected(true).aria_selected(true);
            }
            trail = trail.child(crumb);
        }
        let play = button("folder-play", t!("find.folder-play-all"))
            .primary()
            .icon(IconName::Play)
            .disabled(self.source.is_none())
            .on_click(cx.listener(|view, _: &ClickEvent, _, _| view.play_current()));
        let controls = h_flex()
            .max_w_full()
            .items_center()
            .gap_2()
            .child(back)
            .child(forward)
            .child(trail);
        crate::page::header(
            t!("find.browse-folders"),
            controls,
            Some(play.into_any_element()),
            tokens,
        )
    }

    fn crumbs(&self) -> Vec<(String, String)> {
        let mut crumbs = vec![(t!("find.folder-root").to_string(), String::new())];
        let mut path = String::new();
        for segment in self.path.split('/').filter(|segment| !segment.is_empty()) {
            if !path.is_empty() {
                path.push('/');
            }
            path.push_str(segment);
            crumbs.push((segment.to_owned(), path.clone()));
        }
        crumbs
    }

    fn content(&self, tokens: &Tokens, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.source.is_none() {
            let action = button("folders-open-sources", t!("find.folders-add"))
                .primary()
                .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                    view.ui.nav.go(
                        Route {
                            kind: RouteKind::Sources,
                            id: None,
                            text: None,
                        },
                        cx,
                    );
                }));
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    empty_state(
                        IconName::Folder,
                        t!("find.folders-empty-title"),
                        t!("find.folders-empty-help"),
                    )
                    .action(action),
                )
                .into_any_element();
        }
        if self.loading && self.folders.is_empty() && self.tracks.is_empty() {
            return div()
                .size_full()
                .p_4()
                .child(v_flex().gap_3().children((0..6).map(|_| skeleton(px(260.0), px(14.0)))))
                .into_any_element();
        }
        if let Some(error) = &self.error
            && self.folders.is_empty()
            && self.tracks.is_empty()
        {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state(
                    IconName::DangerTriangle,
                    t!("find.folder-error-title"),
                    error_text(error),
                ))
                .into_any_element();
        }
        let track_total = self.track_total.unwrap_or(self.tracks.len() as u32);
        if !self.loading && self.folders.is_empty() && track_total == 0 && self.error.is_none() {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(empty_state(
                    IconName::Folder,
                    t!("find.folder-empty-title"),
                    t!("find.folder-empty-help"),
                ))
                .into_any_element();
        }
        let mut body = v_flex().size_full().min_h_0().gap_2().p_4();
        if let Some(error) = &self.error {
            body = body.child(
                div()
                    .text_size(px(13.0))
                    .text_color(tokens.danger)
                    .child(text!(error_text(error))),
            );
        }
        if !self.folders.is_empty() {
            let visible = self.folders.len().min(5);
            let height = px(ROW_HEIGHT * visible as f32);
            let list = uniform_list(
                "folder-list",
                self.folders.len(),
                cx.processor(
                    move |view: &mut FolderView,
                          range: Range<usize>,
                          _window: &mut Window,
                          cx: &mut Context<FolderView>| view.render_folder_rows(range, cx),
                ),
            )
            .h(height)
            .w_full()
            .track_scroll(&self.folder_scroll);
            body = body.child(list);
        }
        if track_total > 0 || !self.tracks.is_empty() {
            let tracks = uniform_list(
                "folder-track-list",
                self.tracks.len(),
                cx.processor(
                    move |view: &mut FolderView,
                          range: Range<usize>,
                          _window: &mut Window,
                          cx: &mut Context<FolderView>| view.render_track_rows(range, cx),
                ),
            )
            .size_full()
            .track_scroll(&self.tracks_scroll);
            let mut track_area = div()
                .id("folder-tracks")
                .test_support()
                .flex_1()
                .min_h_0()
                .relative()
                .track_focus(&self.tracks_focus)
                .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let handled = match event.keystroke.key.as_str() {
                        "down" => view.move_track_selection(true, cx),
                        "up" => view.move_track_selection(false, cx),
                        "enter" if !event.is_held => view.activate_track_selection(cx),
                        _ => false,
                    };
                    if handled {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(tracks);
            if self.tracks_focus.is_focused(window) && window.last_input_was_keyboard() {
                track_area = track_area.focus_ring_style(window, cx);
            }
            body = body.child(track_area);
        }
        body.into_any_element()
    }
}
