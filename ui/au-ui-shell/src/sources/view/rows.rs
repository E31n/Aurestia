//! Source rows and actions, in the engine's priority order.

use au_contracts::engine::{Intent, SourceIntent, SourceState, SourceStatus};
use au_contracts::ids::SourceId;
use au_contracts::provider::{Capabilities, SourceKind};
use au_ui_kit::controls::{
    ButtonVariants as _, DropdownMenu as _, IconSized as _, Sizable as _, button, icon_button, menu_item, popup_menu,
    switch_only,
};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::Icon;
use gpui_kit::{
    Anchor, AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Styled as _, div, px, relative, text,
};

use super::super::model::{
    StateTone, display_name, format_last_sync, is_insecure_url, is_opened_files, kind_label, reorder_intents,
    state_display,
};
use super::{Panel, RemoveConfirm, SourcesView, source_icon};

impl SourcesView {
    fn reorder(&mut self, id: SourceId, up: bool, cx: &mut Context<Self>) {
        let slice = self.ui.engine.slices().sources.borrow().clone();
        for intent in reorder_intents(&slice.sources, id, up) {
            self.ui.engine.dispatch(Intent::Source(intent));
        }
        cx.notify();
    }

    fn source_actions(
        &self,
        status: &SourceStatus,
        position: usize,
        total_sources: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = status.config.id;
        let name = display_name(&status.config);
        let opened = is_opened_files(&status.config);
        let indexable = status.capabilities.contains(Capabilities::INDEXABLE) && !opened && status.config.enabled;
        let can_move_up = position > 0;
        let can_move_down = position + 1 < total_sources;

        let switch_label = t!("sources.toggle-label", name = name.to_string());
        let engine_toggle = self.ui.engine.clone();
        let toggle = switch_only(format!("source-toggle-{}", id.0), switch_label, status.config.enabled).on_change(
            move |next: &bool, _, _| {
                engine_toggle.dispatch(Intent::Source(SourceIntent::SetEnabled { id, on: *next }));
            },
        );

        let menu_label = t!("sources.menu-label", name = name.to_string());
        let edit_cfg = status.config.clone();
        let remove_name = name;
        let weak = cx.weak_entity();
        let engine_menu = self.ui.engine.clone();
        let menu = icon_button(format!("source-menu-{}", id.0), IconName::MenuDots, menu_label)
            .sized(px(40.0), px(18.0))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, _| {
                let mut menu = popup_menu(menu, window);
                let mut had_items = false;
                if indexable {
                    let e1 = engine_menu.clone();
                    let e2 = engine_menu.clone();
                    menu = menu
                        .item(menu_item(t!("sources.menu-rescan"), IconName::Refresh, move |_, _| {
                            e1.dispatch(Intent::Source(SourceIntent::Rescan { id, full: false }));
                        }))
                        .item(menu_item(
                            t!("sources.menu-full-scan"),
                            IconName::Refresh,
                            move |_, _| {
                                e2.dispatch(Intent::Source(SourceIntent::Rescan { id, full: true }));
                            },
                        ));
                    had_items = true;
                }
                if !opened {
                    let cfg = edit_cfg.clone();
                    let weak_edit = weak.clone();
                    menu = menu.item(menu_item(t!("sources.menu-edit"), IconName::Pen, move |window, cx| {
                        let cfg = cfg.clone();
                        let _ = weak_edit.update(cx, |view, cx| view.open_edit_form(cfg, window, cx));
                    }));
                    had_items = true;
                }
                if can_move_up {
                    let weak_up = weak.clone();
                    menu = menu.item(menu_item(
                        t!("sources.menu-move-up"),
                        IconName::ArrowUp,
                        move |_, cx| {
                            let _ = weak_up.update(cx, |view, cx| view.reorder(id, true, cx));
                        },
                    ));
                    had_items = true;
                }
                if can_move_down {
                    let weak_down = weak.clone();
                    menu = menu.item(menu_item(
                        t!("sources.menu-move-down"),
                        IconName::ArrowDown,
                        move |_, cx| {
                            let _ = weak_down.update(cx, |view, cx| view.reorder(id, false, cx));
                        },
                    ));
                    had_items = true;
                }
                if had_items {
                    menu = menu.separator();
                }
                let weak_remove = weak.clone();
                let remove_name = remove_name.clone();
                menu.item(
                    au_ui_kit::controls::PopupMenuItem::new(t!("sources.menu-remove"))
                        .icon(Icon::new(IconName::TrashBinTrash))
                        .danger()
                        .on_click(move |_, window, cx| {
                            let _ = weak_remove.update(cx, |view, cx| {
                                let target = RemoveConfirm {
                                    id,
                                    name: remove_name.clone(),
                                };
                                view.show_panel(Panel::Remove(target), window, cx);
                            });
                        }),
                )
            });

        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .child(toggle)
            .child(menu)
            .into_any_element()
    }

    pub(super) fn render_source_card(
        &self,
        status: &SourceStatus,
        position: usize,
        total_sources: usize,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = status.config.id;
        let name = display_name(&status.config);
        let opened = is_opened_files(&status.config);
        let (state_text, tone) = state_display(status);
        let state_color = match tone {
            StateTone::Muted => tokens.ink_muted,
            StateTone::Positive => tokens.positive,
            StateTone::Accent => tokens.accent,
            StateTone::Warning => tokens.warning,
            StateTone::Danger => tokens.danger,
        };
        let track_text = t!("sources.track-count", count = status.tracks);
        let enabled = status.config.enabled;
        let expanded = self.expanded.contains(&id);
        let insecure = status.config.base_url.as_deref().is_some_and(is_insecure_url);
        let problem = enabled && (matches!(tone, StateTone::Danger | StateTone::Warning) || insecure);
        let details_label = if expanded {
            t!("sources.hide-details", name = name.to_string())
        } else {
            t!("sources.show-details", name = name.to_string())
        };
        let details = icon_button(
            format!("source-details-{}", id.0),
            if expanded {
                IconName::AltArrowDown
            } else {
                IconName::AltArrowRight
            },
            details_label,
        )
        .sized(px(40.0), px(16.0))
        .aria_expanded(expanded)
        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
            if expanded {
                view.expanded.retain(|item| *item != id);
                if view.libraries.as_ref().is_some_and(|picker| picker.source() == id) {
                    view.libraries = None;
                }
            } else {
                view.expanded.push(id);
            }
            cx.notify();
        }));

        let kind = if status.config.kind == SourceKind::Local {
            t!("sources.kind-local-short")
        } else {
            kind_label(status.config.kind)
        };
        let mut meta = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_1()
            .text_size(px(12.0))
            .text_color(tokens.ink_muted);
        if !opened && kind != name {
            meta = meta.child(div().id(format!("source-kind-{}", id.0)).child(text!(kind)));
        }
        meta = meta.child(div().id(format!("source-tracks-{}", id.0)).child(text!(track_text)));

        let identity = div()
            .flex()
            .flex_grow_1()
            .flex_basis(px(260.0))
            .min_w_0()
            .items_center()
            .gap_2()
            .child(details)
            .child(source_icon(status.config.kind, enabled, tokens))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id(format!("source-name-{}", id.0))
                            .truncate()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if enabled { tokens.ink } else { tokens.ink_muted })
                            .child(text!(name)),
                    )
                    .child(meta),
            );

        let mut state = div()
            .flex()
            .flex_col()
            .gap_1()
            .min_w_0()
            .flex_basis(px(120.0))
            .flex_grow_1()
            .text_size(px(13.0))
            .child(
                div()
                    .id(format!("source-state-{}", id.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_color(state_color)
                    .child(div().size(px(7.0)).flex_shrink_0().rounded_full().bg(state_color))
                    .child(div().flex_1().min_w_0().child(text!(state_text))),
            );
        if enabled && insecure && !expanded {
            state = state.child(div().text_color(tokens.warning).child(text!(t!("sources.unencrypted"))));
        }
        let mut controls = div().flex().items_center().justify_end().flex_wrap().gap_2();
        if enabled && matches!(status.state, SourceState::Syncing { .. }) {
            let engine = self.ui.engine.clone();
            controls = controls.child(
                button(format!("source-cancel-scan-{}", id.0), t!("sources.cancel-scan"))
                    .ghost()
                    .small()
                    .on_click(move |_, _, _| {
                        engine.dispatch(Intent::Source(SourceIntent::CancelScan { id }));
                    }),
            );
        } else if problem && !opened {
            let cfg = status.config.clone();
            let action = if matches!(status.state, SourceState::NeedsLogin) {
                t!("sources.sign-in")
            } else {
                t!("sources.fix")
            };
            controls = controls.child(button(format!("source-fix-{}", id.0), action).small().on_click(
                cx.listener(move |view, _: &ClickEvent, window, cx| view.open_edit_form(cfg.clone(), window, cx)),
            ));
        }

        // Wrap the whole status/actions group under the name before wrapping individual controls.
        let activity = div()
            .flex()
            .flex_wrap()
            .flex_grow_1()
            .flex_basis(px(350.0))
            .min_w_0()
            .items_center()
            .justify_end()
            .gap_2()
            .child(state)
            .child(controls.child(self.source_actions(status, position, total_sources, cx)));
        let mut card = div()
            .id(format!("source-card-{}", id.0))
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .px_3()
            .py_3()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(identity)
                    .child(activity),
            );
        if position > 0 {
            card = card.border_t_1().border_color(tokens.border);
        }
        if enabled
            && let SourceState::Syncing {
                done,
                total: Some(total),
            } = status.state
            && total > 0
        {
            let ratio = (done as f32 / total as f32).clamp(0.0, 1.0);
            card = card.child(
                div()
                    .w_full()
                    .h(px(3.0))
                    .rounded_full()
                    .bg(tokens.surface_raised)
                    .child(
                        div()
                            .h_full()
                            .w(relative(ratio))
                            .rounded_full()
                            .bg(tokens.accent_fill()),
                    ),
            );
        }

        if expanded {
            let mut info = div()
                .flex()
                .flex_wrap()
                .gap_3()
                .text_size(px(12.0))
                .text_color(tokens.ink_muted)
                .child(text!(format_last_sync(status.last_sync_at)));
            if opened {
                info = info.child(text!(t!("sources.opened-files-help")));
            }
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .rounded(px(10.0))
                    .bg(tokens.background)
                    .child(info)
                    .child(self.render_source_details(status, opened, tokens, cx)),
            );
        }
        card.into_any_element()
    }
}
