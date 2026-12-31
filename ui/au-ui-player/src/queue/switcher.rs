//! The head of the queue panel: its name, the queues to look at, and the undo offer.

use au_contracts::engine::{Intent, QueueIntent, SettingKey, SettingsIntent};
use au_contracts::ids::QueueId;
use au_ui_kit::controls::{ButtonVariants, Selectable, Sizable, button, switch};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Role,
    StatefulInteractiveElement, Styled, TestSupportExt, div, px, text,
};

use super::QueueView;
use super::row::DragEntry;

impl QueueView {
    pub(super) fn render_header(&self, _tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let embedded = self.ui.nav.current(cx).kind == au_contracts::nav::RouteKind::Player;
        let show_clear = self.viewed == self.slice.active && self.slice.count > 0 && self.clear.is_none();
        let mut actions = h_flex().items_center().gap_2();
        if show_clear {
            let queue = self.viewed;
            let revision = self.slice.revision;
            let clear = button("queue-clear-button", t!("queue.clear"))
                .ghost()
                .small()
                .icon(IconName::TrashBinTrash)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    if view.viewed == queue && view.slice.revision == revision {
                        view.begin_clear(cx);
                    }
                }));
            actions = actions.child(div().id("queue-clear").test_support().flex().child(clear));
        }
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .pl(px(20.0))
            .pr(px(if embedded { 48.0 } else { 20.0 }))
            .h(px(if embedded { 56.0 } else { 68.0 }))
            .flex_shrink_0()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(if embedded { 16.0 } else { 23.0 }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(id = "queue-heading", t!("queue.title"))),
            )
            .child(actions)
            .into_any_element()
    }

    pub(super) fn render_switcher(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let slice = &self.slice;
        let mut panel = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_3()
            .px(px(16.0))
            .pb(px(12.0))
            .border_b_1()
            .border_color(tokens.sheet_edge);
        let mut row = h_flex().min_w_0().flex_wrap().items_center().justify_end().gap_2();
        if slice.queues.len() >= 2 {
            // Tabs can wrap independently of the actions in a narrow Now Playing panel.
            let mut tabs = h_flex()
                .id("queue-tabs")
                .w_full()
                .max_h(px(112.0))
                .overflow_y_scroll()
                .flex_wrap()
                .items_center()
                .gap_2();
            for (index, summary) in slice.queues.iter().enumerate() {
                let key = summary.id.0.max(0) as usize;
                let icon = IconName::from_name(&summary.icon).unwrap_or(IconName::Playlist);
                let song = summary
                    .current_title
                    .clone()
                    .unwrap_or_else(|| t!("queue.nothing-playing").to_string());
                let position = crate::format_time(summary.position_ms);
                let is_viewed = summary.id == self.viewed;
                let is_active = summary.id == slice.active;
                let mut label = format!("{} — {} — {}", summary.name, song, position);
                if is_active {
                    label.push_str(" — ");
                    label.push_str(&t!("queue.playing"));
                }
                let content = h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(("queue-tab-icon", key))
                            .role(Role::Image)
                            .aria_label(icon.name())
                            .flex_shrink_0()
                            .child(Icon::new(icon).with_size(px(16.0)))
                            .test_support(),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .items_start()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink)
                                    .child(summary.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.0))
                                    .text_color(tokens.ink_muted)
                                    .child(format!("{song} · {position}")),
                            ),
                    );
                let id = summary.id;
                let previous = index.checked_sub(1).map(|i| slice.queues[i].id);
                let next = slice.queues.get(index + 1).map(|queue| queue.id);
                let tab = Button::new(("queue-tab-button", key))
                    .key_context("AuTabs")
                    .ghost()
                    .w(px(220.0))
                    .h(px(52.0))
                    .accessibility_label(label)
                    .selected(is_viewed)
                    .aria_selected(is_viewed)
                    .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        match event.keystroke.key.as_str() {
                            "left" | "up" => {
                                if let Some(target) = previous {
                                    window.focus_prev(cx);
                                    view.look_at(target, cx);
                                }
                            }
                            "right" | "down" => {
                                if let Some(target) = next {
                                    window.focus_next(cx);
                                    view.look_at(target, cx);
                                }
                            }
                            _ => return,
                        }
                        window.prevent_default();
                        cx.stop_propagation();
                    }))
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| view.look_at(id, cx)))
                    .child(content);
                tabs = tabs.child(div().id(("queue-tab", key)).test_support().flex().child(tab));
            }
            panel = panel.child(tabs);
        }
        if self.viewed != slice.active {
            let queue = self.viewed;
            let active = slice.active;
            let switch = button("queue-switch-button", t!("queue.switch"))
                .primary()
                .small()
                .icon(IconName::Play)
                .on_click(cx.listener(move |view, _: &ClickEvent, _, _| {
                    let latest = view.ui.engine.slices().queue.borrow().clone();
                    if view.viewed == queue && latest.active == active && latest.queues.iter().any(|q| q.id == queue) {
                        view.ui.engine.dispatch(Intent::Queue(QueueIntent::Switch { queue }));
                    }
                }));
            row = row.child(div().id("queue-switch").test_support().flex().child(switch));
        }
        if self.can_remove_empty_queue(self.viewed) {
            let queue = self.viewed;
            row = row.child(
                button("queue-remove-empty", t!("queue.remove-empty"))
                    .small()
                    .ghost()
                    .icon(IconName::TrashBinTrash)
                    .on_click(cx.listener(move |view, _: &ClickEvent, _, _| {
                        if view.viewed == queue && view.can_remove_empty_queue(queue) {
                            view.ui.engine.dispatch(Intent::Queue(QueueIntent::Delete { queue }));
                        }
                    })),
            );
        }
        let new_queue = button("queue-new-button", t!("queue.new-queue"))
            .small()
            .icon(IconName::Add)
            .on_click(cx.listener(|view, _: &ClickEvent, _, _| view.create_queue()));
        row = row.child(div().id("queue-new").test_support().flex().child(new_queue));
        panel
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_2()
                    .justify_between()
                    .child(self.render_tabs(tokens, cx))
                    .child(row),
            )
            .child(self.autoplay_control(tokens, cx))
            .into_any_element()
    }

    fn can_remove_empty_queue(&self, id: QueueId) -> bool {
        let slice = self.ui.engine.slices().queue.borrow();
        slice.queues.len() > 1
            && slice.queues.iter().any(|q| q.id == id && q.count == 0)
            && (id != slice.active || slice.count == 0)
            && self.clear.as_ref().is_none_or(|pending| pending.queue != id)
    }

    fn autoplay_control(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let slices = self.ui.engine.slices();
        let enabled = slices.settings.borrow().autoplay();
        let count = slices.library.borrow().tracks;
        h_flex()
            .key_context("AuButton")
            .w_full()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                switch("queue-autoplay", t!("queue.autoplay"), enabled).on_change(cx.listener(
                    |view, on: &bool, _, _| {
                        view.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                            key: SettingKey::PlaybackAutoplay,
                            value: (*on).into(),
                        }));
                    },
                )),
            )
            .child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("queue.songs", count = count))),
            )
            .into_any_element()
    }

    pub(super) fn render_undo_bar(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let message = if self.viewed == self.slice.active {
            t!("queue.cleared")
        } else {
            t!("queue.active-cleared")
        };
        let undo = button("queue-undo-button", t!("queue.undo"))
            .small()
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.undo_clear(cx)));
        h_flex()
            .id("queue-undo-bar")
            .mx(px(16.0))
            .mb(px(8.0))
            .px(px(12.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(tokens.surface_raised)
            .border_1()
            .border_color(tokens.border)
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .child(text!(id = "queue-cleared-text", message)),
            )
            .child(div().id("queue-undo").test_support().flex().child(undo))
            .test_support()
            .into_any_element()
    }

    pub(super) fn render_footer(&self, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let active = self.viewed == self.slice.active;
        let count = self.total();
        let mut footer = div()
            .id("queue-drop-end")
            .w_full()
            .h(px(40.0))
            .flex_shrink_0()
            .px(px(20.0))
            .flex()
            .items_center()
            .border_t_1()
            .border_color(tokens.sheet_edge)
            .text_size(px(12.0))
            .text_color(tokens.ink_muted)
            .child(text!(id = "queue-footer-count", t!("queue.songs", count = count)));
        if self.tab != super::Tab::Tracks && self.groups.loading() {
            footer = footer
                .justify_between()
                .child(text!(id = "queue-loading", t!("queue.loading")));
        }
        if active && self.tab == super::Tab::Tracks {
            footer = footer.on_drop(cx.listener(|view, drag: &DragEntry, window, cx| {
                view.drop_entry(drag, None, window, cx);
            }));
        }
        footer.test_support().into_any_element()
    }

    fn look_at(&mut self, id: QueueId, cx: &mut Context<Self>) {
        let active = self.slice.active;
        if id == active {
            self.pinned = None;
        } else if self.slice.queues.iter().any(|queue| queue.id == id) {
            self.pinned = Some(id);
        } else {
            return;
        }
        if id == self.viewed {
            return;
        }
        let revision = if id == active { Some(self.slice.revision) } else { None };
        self.viewed = id;
        self.groups = Default::default();
        self.selected = None;
        self.optimistic = None;
        self.pager.reset(revision, id != active);
        self.reset_rows();
        self.pending_scroll = self.open_scroll_target();
        cx.notify();
    }

    fn create_queue(&mut self) {
        // Create also activates the new queue. A prior preview must not hide it.
        self.pinned = None;
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Create {
            name: t!("queue.new-name").to_string(),
            icon: IconName::Playlist.name().to_owned(),
        }));
    }
}
