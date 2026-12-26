//! Shared page margins and a stable second line for counts and actions.

use au_ui_kit::Tokens;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Div, FontWeight, IntoElement, ParentElement as _, SharedString, Styled as _, Window, div, px, text,
};

pub(crate) fn narrow(window: &Window) -> bool {
    window.viewport_size().width < px(720.)
}

pub(crate) fn page(window: &Window, tokens: &Tokens) -> Div {
    v_flex()
        .size_full()
        .gap_4()
        .p(if narrow(window) { px(16.) } else { px(24.) })
        .bg(tokens.background)
        .text_color(tokens.ink)
}

/// Wrap the tools below the count when the available column is too narrow.
pub(crate) fn header(title: SharedString, detail: impl IntoElement, tools: Option<AnyElement>, tokens: &Tokens) -> Div {
    v_flex()
        .w_full()
        .flex_shrink_0()
        .gap_1()
        .child(
            div()
                .truncate()
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text!(title)),
        )
        .child(
            h_flex()
                .w_full()
                .min_h(px(40.))
                .items_center()
                .flex_wrap()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .max_w_full()
                        .text_size(px(14.))
                        .text_color(tokens.ink_muted)
                        .child(detail),
                )
                .children(tools),
        )
}
