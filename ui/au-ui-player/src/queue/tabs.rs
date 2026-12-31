//! Group browsing and keyboard navigation share the queue panel's focus.

use std::ops::Range;

use au_ui_kit::controls::{ButtonVariants, Selectable, Sizable, button, icon_button};
use au_ui_kit::{IconName, Tokens, cover, t};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Role,
    ScrollStrategy, StatefulInteractiveElement, Styled, TestSupportExt, Window, div, px, text, uniform_list,
};

use super::groups::Tab;
use super::{QueueView, ROW_HEIGHT};

impl QueueView {
    pub(super) fn render_tabs(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let mut tabs = h_flex()
            .flex_basis(px(252.0))
            .flex_grow_1()
            .min_w_0()
            .max_w(px(440.0))
            .p(px(3.0))
            .gap(px(3.0))
            .rounded(px(12.0))
            .bg(tokens.surface_raised);
        for (tab, id, label) in [
            (Tab::Tracks, "queue-view-tracks", t!("queue.tracks")),
            (Tab::Albums, "queue-view-albums", t!("queue.albums")),
            (Tab::Artists, "queue-view-artists", t!("queue.artists")),
        ] {
            let active = self.tab == tab;
            let control = button(("queue-view-button", tab as usize), label)
                .key_context("AuTabs")
                .ghost()
                .small()
                .w_full()
                .h(px(32.0))
                .rounded(px(9.0))
                .selected(active)
                .aria_selected(active)
                .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                    if !event.keystroke.modifiers.modified()
                        && let Some(target) = adjacent_tab(tab, &event.keystroke.key)
                    {
                        view.select_tab(target, window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                    view.select_tab(tab, window, cx);
                }));
            let control = if active {
                control.bg(tokens.accent_soft_fill()).text_color(tokens.accent_soft_ink)
            } else {
                control.text_color(tokens.ink_muted)
            };
            tabs = tabs.child(div().id(id).test_support().flex().flex_1().min_w_0().child(control));
        }
        tabs.into_any_element()
    }

    fn select_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if tab != self.tab {
            self.tab = tab;
            self.groups.selected = None;
            self.groups.scroll = Default::default();
            if tab == Tab::Tracks {
                self.pause_groups();
            } else {
                self.pager.visible_changed(0..0);
            }
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn render_groups(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        if self.groups.failed {
            let retry = button("queue-retry", t!("queue.retry")).on_click(cx.listener(|view, _, window, cx| {
                window.focus(&view.focus, cx);
                view.groups = Default::default();
                let active = view.viewed == view.slice.active;
                view.pager.reset(active.then_some(view.slice.revision), !active);
                view.rebuild_rows();
                cx.notify();
            }));
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(div().id("queue-retry-groups").test_support().flex().child(retry))
                .into_any_element();
        }
        let len = self.group_rows().len();
        if len == 0 {
            return div()
                .p(px(16.0))
                .text_color(tokens.ink_muted)
                .child(text!(t!("queue.loading")))
                .into_any_element();
        }
        uniform_list(
            "queue-groups",
            len,
            cx.processor(
                |view: &mut QueueView, range: Range<usize>, _: &mut Window, cx: &mut Context<QueueView>| {
                    let tokens = *Tokens::get(cx);
                    range
                        .map(|index| view.group_row(index, &tokens, cx))
                        .collect::<Vec<_>>()
                },
            ),
        )
        .size_full()
        .track_scroll(&self.groups.scroll)
        .into_any_element()
    }

    fn group_row(&self, index: usize, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let Some(group) = self.group_rows().get(index) else {
            return div().into_any_element();
        };
        let selected = self.groups.selected == Some(index);
        let active = self.viewed == self.slice.active;
        let current = active
            && self.slice.current.is_some()
            && self
                .slice
                .place
                .is_some_and(|at| group.positions.binary_search(&at).is_ok());
        let count = t!("queue.songs", count = group.positions.len() as u32);
        let mut label = format!("{} — {count}", group.title);
        if group.route.is_none() {
            label.push_str(" — ");
            label.push_str(&t!("queue.show-in-queue"));
        }
        if current {
            label.push_str(" — ");
            label.push_str(&t!("queue.section-now-playing"));
        }
        let content = h_flex()
            .id(("queue-group", index))
            .test_support()
            .role(Role::Button)
            .aria_label(label)
            .aria_selected(selected)
            .flex_1()
            .h_full()
            .min_w_0()
            .gap_3()
            .cursor_pointer()
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                window.focus(&view.focus, cx);
                view.open_group(index, window, cx);
            }))
            .child(cover::cover(group.cover, px(40.0)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if current { tokens.accent_soft_ink } else { tokens.ink })
                            .child(text!(id = ("queue-group-title", index), group.title.clone())),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("queue-group-count", index), count)),
                    ),
            )
            .child(
                Icon::new(IconName::AltArrowRight)
                    .with_size(px(14.0))
                    .text_color(tokens.ink_muted),
            );
        let mut row = h_flex()
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(12.0))
            .gap_2()
            .rounded(px(10.0))
            .child(content);
        if selected {
            row = row.bg(tokens.selection);
        } else if current {
            row = row.bg(tokens.accent_soft_fill());
        } else {
            row = row.hover(|style| style.bg(tokens.hover));
        }
        if active {
            let queue = self.viewed;
            let revision = self.slice.revision;
            let tab = self.tab;
            let play = icon_button(
                ("queue-play-group-button", index),
                IconName::Play,
                t!("queue.play-group", name = group.title.clone()),
            )
            .on_click(cx.listener(move |view, _, window, cx| {
                if view.viewed != queue || view.slice.revision != revision || view.tab != tab {
                    return;
                }
                window.focus(&view.focus, cx);
                view.groups.selected = Some(index);
                view.play_group(index);
                cx.notify();
            }));
            row = row.child(div().id(("queue-play-group", index)).test_support().flex().child(play));
        }
        row.into_any_element()
    }

    fn open_group(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.group_rows().get(index) else {
            return;
        };
        if let Some(route) = group.route.clone() {
            self.ui.nav.go(route, cx);
        } else {
            let first = group.positions[0];
            self.selected = Some(super::rows::Selection {
                ordinal: group.first_ordinal,
                index: first,
            });
            self.pending_scroll = self.rows.iter().position(|row| row.item_index() == Some(first));
            self.select_tab(Tab::Tracks, window, cx);
        }
    }

    fn play_group(&self, index: usize) {
        if let Some(group) = self.group_rows().get(index) {
            self.jump_to(group.first_ordinal);
        }
    }

    pub(super) fn tab_key(&mut self, key: &str, held: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(tab) = adjacent_tab(self.tab, key) {
            self.select_tab(tab, window, cx);
            return true;
        }
        if self.tab == Tab::Tracks || self.groups.failed {
            return false;
        }
        let Some(last) = self.group_rows().len().checked_sub(1) else {
            return false;
        };
        let selected = self.groups.selected;
        match key {
            "up" | "down" | "home" | "end" => {
                let index = match key {
                    "home" => 0,
                    "end" => last,
                    "up" => selected.map_or(last, |i| i.saturating_sub(1)),
                    _ => selected.map_or(0, |i| (i + 1).min(last)),
                };
                self.groups.selected = Some(index);
                self.groups.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                cx.notify();
            }
            "enter" | "space" => {
                if !held && let Some(index) = selected {
                    if key == "enter" {
                        self.open_group(index, window, cx);
                    } else {
                        self.play_group(index);
                    }
                }
            }
            _ => return false,
        }
        true
    }
}

fn adjacent_tab(from: Tab, key: &str) -> Option<Tab> {
    match (from, key) {
        (Tab::Tracks, "right") | (Tab::Artists, "left") => Some(Tab::Albums),
        (Tab::Albums, "right") | (Tab::Tracks, "left") => Some(Tab::Artists),
        (Tab::Artists, "right") | (Tab::Albums, "left") => Some(Tab::Tracks),
        _ => None,
    }
}
