//! Choosing a source kind or confirming a removal.

use au_contracts::provider::SourceKind;
use au_ui_kit::controls::{ButtonVariants as _, IconSized as _, Sizable as _, button, icon_button};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, Length, ParentElement as _,
    Styled as _, div, px, text,
};

use super::super::model::kind_label;
use super::{RemoveConfirm, SourcesView, source_icon};

impl SourcesView {
    pub(super) fn render_kind_picker(&self, tokens: Tokens, cx: &mut Context<Self>) -> AnyElement {
        let choices = [
            ("sources-add-local", SourceKind::Local, "sources.kind-local-help"),
            (
                "sources-add-subsonic",
                SourceKind::Subsonic,
                "sources.kind-subsonic-help",
            ),
            (
                "sources-add-jellyfin",
                SourceKind::Jellyfin,
                "sources.kind-jellyfin-help",
            ),
            ("sources-add-plugin", SourceKind::HttpPlugin, "sources.kind-plugin-help"),
        ];
        let mut grid = div().flex().flex_wrap().gap_3().w_full();
        for (id, kind, help_key) in choices {
            let title = kind_label(kind);
            let help = t!(help_key);
            let mut choice = Button::new(id)
                .ghost()
                .w_full()
                .h(Length::Auto)
                .min_h(px(84.0))
                .p_3()
                .rounded(px(12.0))
                .border_1()
                .border_color(tokens.border)
                .bg(tokens.surface_raised)
                .accessibility_label(format!("{title}. {help}"))
                .child(
                    div()
                        .flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_3()
                        .whitespace_normal()
                        .child(source_icon(kind, true, tokens))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(tokens.ink)
                                        .child(title),
                                )
                                .child(div().text_size(px(12.0)).text_color(tokens.ink_muted).child(help)),
                        )
                        .child(
                            Icon::new(IconName::AltArrowRight)
                                .with_size(px(16.0))
                                .text_color(tokens.ink_muted),
                        ),
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
                    view.open_add_form(kind, window, cx);
                }));
            if kind == SourceKind::Local {
                choice = choice.track_focus(&self.panel_focus);
            }
            grid = grid.child(div().flex_grow_1().min_w_0().flex_basis(px(312.0)).child(choice));
        }

        div()
            .id("sources-kind-picker")
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .rounded(px(16.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .id("sources-kind-picker-title")
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(text!(t!("sources.add-source-title"))),
                            )
                            .child(
                                div()
                                    .id("sources-kind-picker-help")
                                    .text_size(px(13.0))
                                    .text_color(tokens.ink_muted)
                                    .child(text!(t!("sources.choose-kind-help"))),
                            ),
                    )
                    .child(
                        icon_button("sources-kind-picker-close", IconName::Close, t!("sources.form-cancel"))
                            .sized(px(40.0), px(18.0))
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.show_overview(window, cx);
                            })),
                    ),
            )
            .child(grid)
            .into_any_element()
    }

    pub(super) fn render_remove_confirm(
        &self,
        target: &RemoveConfirm,
        tokens: Tokens,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = t!("sources.remove-title", name = target.name.to_string());
        div()
            .id("sources-remove-confirm")
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(12.0))
            .bg(tokens.surface)
            .border_1()
            .border_color(tokens.danger)
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_2()
                    .child(
                        Icon::new(IconName::DangerTriangle)
                            .with_size(px(18.0))
                            .text_color(tokens.danger),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .id("sources-remove-title")
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(tokens.ink)
                                    .child(text!(title)),
                            )
                            .child(
                                div()
                                    .id("sources-remove-help")
                                    .text_size(px(13.0))
                                    .text_color(tokens.ink_muted)
                                    .child(text!(t!("sources.remove-help"))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("sources-remove-cancel", t!("sources.remove-cancel"))
                            .ghost()
                            .track_focus(&self.panel_focus)
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.show_overview(window, cx);
                            })),
                    )
                    .child(
                        button("sources-remove-confirm-btn", t!("sources.remove-confirm"))
                            .danger()
                            .on_click(cx.listener(|view, _: &ClickEvent, window, cx| {
                                view.confirm_remove_now(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }
}
