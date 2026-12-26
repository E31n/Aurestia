//! Shared page margins and a stable second line for counts and actions.

use au_ui_kit::controls::{IconName, button, empty_state};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, FontWeight, IntoElement, ParentElement as _, SharedString, Styled as _,
    Window, canvas, div, px, text,
};

pub(crate) fn narrow(window: &Window) -> bool {
    window.viewport_size().width < px(720.)
}

/// Mouse clicks select rows. A tap should also open or play the row.
pub(crate) fn activates_row(event: &ClickEvent) -> bool {
    if matches!(event, ClickEvent::Touch(_)) {
        event.click_count() == 1
    } else {
        event.click_count() == 2
    }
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

/// Failed reads and successful empty results need different actions.
pub(crate) fn retry<V: 'static>(
    id: &'static str,
    cx: &mut Context<V>,
    reload: fn(&mut V, &mut Context<V>),
) -> AnyElement {
    empty_state(
        IconName::DangerTriangle,
        t!("discover.load-failed"),
        t!("discover.load-help"),
    )
    .action(
        button(id, t!("downloads.retry")).on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
            reload(view, cx);
            cx.notify();
        })),
    )
    .into_any_element()
}

/// Measure the content column, excluding the shell and the page margins.
pub(crate) fn measure_width<V: 'static>(
    previous: f32,
    cx: &Context<V>,
    set: fn(&mut V, f32),
) -> impl IntoElement + use<V> {
    let view = cx.weak_entity();
    canvas(
        move |bounds, window, cx| {
            let width = bounds.size.width.as_f32();
            if width > 0. && (width - previous).abs() > 0.5 {
                window.defer(cx, move |_, cx| {
                    let _ = view.update(cx, |view, cx| {
                        set(view, width);
                        cx.notify();
                    });
                });
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Fit complete cards and leave the unused slots in the last row blank.
pub(crate) fn grid_size(width: f32, target: f32) -> (usize, f32) {
    let width = if width > 0. { width } else { target };
    let columns = ((width + 16.) / (target + 16.)).round().max(1.) as usize;
    (columns, ((width + 16.) / columns as f32 - 16.).min(260.))
}

#[cfg(test)]
mod tests {
    use super::grid_size;

    #[test]
    fn cards_fit_the_column_including_gutters() {
        for width in [110., 288., 328., 688., 1150., 1440.] {
            let (count, size) = grid_size(width, 180.);
            assert!(size > 0. && size <= 260.);
            assert!((size + 16.) * count as f32 - 16. <= width + 0.01);
        }
        assert_eq!(grid_size(328., 180.), (2, 156.));
    }
}
