//! One saved lobby card: a button holding the miniature, with its name and sibling action buttons underneath.

use std::sync::Arc;

use au_contracts::home::{LobbyPreview, PresetSummary};
use au_contracts::ids::{CoverId, PresetId};
use au_ui_kit::controls::{IconSized as _, field, icon_button};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    px, text,
};

use super::mini::miniature;
use super::{Lobbies, Preview};

pub(super) struct Card<'a> {
    pub preset: &'a PresetSummary,
    pub preview: Option<&'a Preview>,
    pub cover_id: Option<CoverId>,
    pub can_delete: bool,
    pub hovered: bool,
    pub renaming: bool,
    pub rename_input: &'a Entity<InputState>,
    pub group_focus: FocusHandle,
    pub card_focus: FocusHandle,
    pub tokens: Tokens,
}

impl Lobbies {
    pub(super) fn draw_card(&self, card: Card<'_>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let preset = card.preset;
        let id = preset.id;
        let key = id.0 as u64;
        let name = preset.name.clone();
        let active = preset.active;
        let tokens = card.tokens;
        let focused = card.group_focus.contains_focused(window, cx);
        let lifted = card.hovered || focused;
        let show_actions = (card.hovered || focused) && !card.renaming;

        let (preview_doc, error): (Option<Arc<LobbyPreview>>, Option<String>) = match card.preview {
            Some(Preview::Ready(doc)) => (Some(doc.clone()), None),
            Some(Preview::Failed(reason)) => (None, Some(reason.clone())),
            Some(Preview::Loading) | None => (None, None),
        };

        let card_label: SharedString = if active {
            t!("customise.open-active", name = name.as_str())
        } else {
            SharedString::from(name.clone())
        };
        let open_focus = card.card_focus.clone();
        let mut card_button = div()
            .id(("lobby-card", key))
            .debug_selector(move || format!("lobby-card-{key}"))
            .role(Role::Button)
            .aria_label(card_label)
            .track_focus(&card.card_focus)
            .tab_index(0)
            .w_full()
            .rounded(px(12.0))
            .cursor_pointer()
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                window.focus(&open_focus, cx);
                view.open(id, cx);
            }))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                if event.is_held {
                    return;
                }
                let k = event.keystroke.key.as_str();
                let space = k == "space" || k == " " || event.keystroke.key_char.as_deref() == Some(" ");
                if k == "enter" || space {
                    view.open(id, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(miniature(preview_doc, card.cover_id, tokens));
        if card.card_focus.is_focused(window) && window.last_input_was_keyboard() {
            card_button = card_button.focus_ring_style(window, cx);
        }

        let footer_left = if card.renaming {
            div()
                .id(("lobby-rename-wrap", key))
                .debug_selector(move || format!("lobby-rename-input-{key}"))
                .flex_1()
                .min_w_0()
                .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        view.cancel_rename(cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                }))
                .child(field(card.rename_input, t!("customise.rename-label")))
                .into_any_element()
        } else {
            let mut row = h_flex().flex_1().min_w_0().items_center().gap_2().child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink)
                    .child(text!(id = ("lobby-name", key), name.clone())),
            );
            if active {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(999.0))
                        .bg(tokens.accent_soft)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.accent_soft_ink)
                        .child(text!(id = ("lobby-active", key), t!("customise.in-use"))),
                );
            }
            row.into_any_element()
        };

        let mut actions = h_flex().flex_shrink_0().items_center().gap_1();
        if show_actions {
            if !preset.builtin {
                let rename_name = name.clone();
                actions = actions.child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(move || format!("lobby-rename-{key}"))
                        .child(
                            icon_button(
                                ("lobby-rename-btn", key),
                                IconName::Pen,
                                t!("customise.rename", name = name.as_str()),
                            )
                            .sized(px(28.0), px(15.0))
                            .text_color(tokens.ink_muted)
                            .on_click(cx.listener(
                                move |view, _: &ClickEvent, window, cx| {
                                    view.begin_rename(id, &rename_name, window, cx);
                                },
                            )),
                        ),
                );
            }
            let dup_name = name.clone();
            actions = actions.child(
                div()
                    .flex_shrink_0()
                    .debug_selector(move || format!("lobby-duplicate-{key}"))
                    .child(
                        icon_button(
                            ("lobby-duplicate-btn", key),
                            IconName::Copy,
                            t!("customise.duplicate", name = name.as_str()),
                        )
                        .sized(px(28.0), px(15.0))
                        .text_color(tokens.ink_muted)
                        .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                            view.duplicate(id, &dup_name, cx);
                        })),
                    ),
            );
            #[cfg(not(target_family = "wasm"))]
            {
                let share_name = name.clone();
                actions = actions.child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(move || format!("lobby-share-{key}"))
                        .child(
                            icon_button(
                                ("lobby-share-btn", key),
                                IconName::Share,
                                t!("customise.share", name = name.as_str()),
                            )
                            .sized(px(28.0), px(15.0))
                            .text_color(tokens.ink_muted)
                            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                                view.share(id, &share_name, cx);
                            })),
                        ),
                );
            }
            if card.can_delete {
                let del_name = name.clone();
                actions = actions.child(
                    div()
                        .flex_shrink_0()
                        .debug_selector(move || format!("lobby-delete-{key}"))
                        .child(
                            icon_button(
                                ("lobby-delete-btn", key),
                                IconName::TrashBinMinimalistic,
                                t!("customise.delete", name = name.as_str()),
                            )
                            .sized(px(28.0), px(15.0))
                            .text_color(tokens.ink_muted)
                            .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                                view.request_delete(id, del_name.clone(), cx);
                            })),
                        ),
                );
            }
        }

        let footer = h_flex()
            .w_full()
            .min_h(px(32.0))
            .items_center()
            .justify_between()
            .gap_2()
            .child(footer_left)
            .child(actions);

        let mut cell = v_flex()
            .id(("lobby-cell", key))
            .relative()
            .flex_1()
            .min_w_0()
            .gap_2()
            .track_focus(&card.group_focus)
            .tab_stop(false)
            .on_hover(cx.listener(move |view, hovered: &bool, _, cx| {
                view.set_hovered(id, *hovered, cx);
            }))
            .child(card_button)
            .child(footer);

        if let Some(reason) = error {
            cell = cell.child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_subtle)
                    .child(text!(
                        id = ("lobby-error", key),
                        t!("customise.load-failed", reason = reason.as_str())
                    )),
            );
        }

        if lifted {
            cell = cell.top(px(-2.0));
        }

        cell.into_any_element()
    }
}

pub(super) fn columns_for(width: gpui_kit::Pixels) -> usize {
    let w = width.as_f32();
    if w < 720.0 {
        1
    } else if w < 1080.0 {
        2
    } else {
        3
    }
}

pub(super) fn id_eq(a: Option<PresetId>, b: PresetId) -> bool {
    a == Some(b)
}
