//! One saved lobby card: a picture of the lobby set into it and, below, its name and the actions somebody sees once
//! they point at the card.

use au_contracts::home::PresetSummary;
use au_ui_kit::controls::{IconSized as _, field, icon_button};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px, text,
};

use super::mini::miniature;
use super::{Lobbies, Preview};

/// Between two cards, both ways.
pub(super) const GAP: Pixels = px(20.);
/// Around the picture. The corners of the card and of the picture share one centre.
pub(super) const INSET: Pixels = px(8.);

pub(super) struct Card<'a> {
    pub preset: &'a PresetSummary,
    pub preview: Option<&'a Preview>,
    /// Without a mouse nobody can point at a card, so its actions are always there.
    pub touch: bool,
    pub can_delete: bool,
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
        let error = match card.preview {
            Some(Preview::Failed(reason)) => Some(reason),
            _ => None,
        };
        let preview = match card.preview {
            Some(Preview::Ready(mini)) => Some(mini.clone()),
            _ => None,
        };
        let card_label: SharedString = if error.is_some() {
            t!("customise.retry")
        } else if active {
            t!("customise.open-active", name = name.as_str())
        } else {
            SharedString::from(name.clone())
        };
        let open_focus = card.card_focus.clone();
        let mut card_button = div()
            .id(("lobby-card", key))
            .debug_selector(move || format!("lobby-card-{key}"))
            .role(Role::Button)
            .key_context("AuButton")
            .aria_label(card_label)
            .aria_selected(active)
            .track_focus(&card.card_focus.clone().tab_stop(true))
            .w_full()
            .rounded(super::mini::RADIUS)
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
            .child(miniature(id, preview, error.is_some(), cx));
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
                    .text_size(px(15.0))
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
                        .bg(tokens.accent)
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(tokens.accent_ink)
                        .child(text!(id = ("lobby-active", key), t!("customise.in-use"))),
                );
            }
            row.into_any_element()
        };

        let mut actions = h_flex().flex_shrink_0().items_center().gap_1();
        if !card.renaming {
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
            if error.is_none() {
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
                                .on_click(cx.listener(
                                    move |view, _: &ClickEvent, _, cx| {
                                        view.share(id, &share_name, cx);
                                    },
                                )),
                            ),
                    );
                }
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

        let focused = card.group_focus.contains_focused(window, cx) && window.last_input_was_keyboard();
        let group = SharedString::from(format!("lobby-{key}"));
        if !card.touch && !focused {
            actions = actions
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.));
        }
        let footer = h_flex()
            .w_full()
            .h(px(44.0))
            .pl(px(8.0))
            .pr(px(4.0))
            .gap_2()
            .child(footer_left)
            .child(actions);
        let mut cell = v_flex()
            .id(("lobby-cell", key))
            .group(group)
            .relative()
            .flex_1()
            .min_w_0()
            .p(INSET)
            .pb_0()
            .rounded(super::mini::RADIUS + INSET)
            .bg(tokens.surface)
            .hover(|style| style.bg(tokens.surface_raised))
            .track_focus(&card.group_focus)
            .tab_stop(false)
            .child(card_button)
            .child(footer);

        #[cfg(not(target_family = "wasm"))]
        if preset.builtin
            && let Some(Preview::Ready(mini)) = card.preview
            && let Some(hero) = &mini.home.doc.hero
            && let Some(id) = crate::spine::library::pack_id(&hero.art, cx)
            && let Some(action) = au_ui_kit::optional::install_button(id, cx)
        {
            cell = cell.child(div().px(px(8.0)).pb(px(10.0)).child(action));
        }

        if let Some(reason) = error {
            cell = cell.child(
                div()
                    .w_full()
                    .px(px(8.0))
                    .pb(px(10.0))
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_subtle)
                    .child(text!(
                        id = ("lobby-error", key),
                        t!("customise.load-failed", reason = reason.as_str())
                    )),
            );
        }

        cell.into_any_element()
    }
}

pub(super) fn columns_for(width: gpui_kit::Pixels) -> usize {
    (((width.as_f32() + GAP.as_f32()) / 360.).floor() as usize).clamp(1, 6)
}
