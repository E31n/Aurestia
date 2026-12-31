//! The dialog owns its playback subscription. Its header and close button stay above the scrolling body.
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::component::{Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestSupportExt as _, Window, div, px, text,
};

use super::signal::{Signal, Stage};
use crate::tabular;

pub(crate) fn open(ui: UiCx, window: &mut Window, cx: &mut App) {
    let info = cx.new(|cx| {
        follow(&ui.engine.slices().playback, cx, |_: &mut AudioInfo, _, _| {});
        AudioInfo(ui)
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(t!("now_playing.audio-info"))
            .centered()
            .w(px(476.))
            .child(info.clone())
    });
}

struct AudioInfo(UiCx);

impl Render for AudioInfo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = Tokens::get(cx);
        let slice = self.0.engine.slices().playback.borrow().clone();
        let mut body = v_flex()
            .id("audio-info-path")
            .test_support()
            .w_full()
            .flex_shrink_0()
            .font_features(tabular())
            .text_size(px(13.))
            .text_color(tokens.ink)
            .py(px(6.));
        let Some(track) = &slice.track else {
            return body.child(text!(t!("now_playing.empty-title")));
        };
        let path = Signal::read(&self.0, &slice, track);
        let count = path.stages.len();
        for (index, stage) in path.stages.into_iter().enumerate() {
            body = body.child(section(stage, index, index + 1 < count, tokens));
        }
        if !path.changes.is_empty() {
            let label = if path.metered {
                t!("audio_info.changed")
            } else {
                t!("audio_info.settings")
            };
            body = body.child(
                h_flex()
                    .w_full()
                    .border_t_1()
                    .border_color(tokens.border_strong)
                    .pt(px(12.))
                    .gap(px(10.))
                    .child(
                        div()
                            .size(px(8.))
                            .rounded_full()
                            .flex_shrink_0()
                            .bg(tokens.accent_fill()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(text!(id = "audio-changes-label", label)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .text_color(tokens.ink_muted)
                                    .child(text!(id = "audio-changes", path.changes.join(" · "))),
                            ),
                    ),
            );
        }
        body
    }
}

fn section(stage: Stage, index: usize, connected: bool, tokens: &Tokens) -> impl IntoElement + use<> {
    let mut marker = v_flex().items_center().flex_shrink_0().child(
        div()
            .size(px(32.))
            .flex_shrink_0()
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(tokens.accent_soft)
            .text_color(tokens.accent_soft_ink)
            .child(Icon::new(stage.icon).with_size(px(17.))),
    );
    if connected {
        marker = marker.child(
            div()
                .flex_1()
                .my(px(4.))
                .w(px(2.))
                .rounded_full()
                .bg(tokens.border_strong),
        );
    }
    let mut heading = pair().items_center().min_h(px(32.)).child(
        div()
            .text_size(px(15.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text!(id = "stage-name", stage.name)),
    );
    if !stage.value.is_empty() {
        heading = heading.child(
            div()
                .min_w_0()
                .text_right()
                .text_color(tokens.accent)
                .text_size(px(18.))
                .font_weight(FontWeight::BOLD)
                .child(text!(id = "stage-value", stage.value)),
        );
    }
    let mut details = v_flex().flex_1().min_w_0().gap(px(4.)).pb(px(18.)).child(heading);
    for (row, (label, value)) in stage.rows.into_iter().enumerate() {
        let mut line = pair().text_color(tokens.ink_muted);
        let mut content = div().min_w_0();
        if let Some(label) = label {
            line = line.child(text!(id = ("detail-name", row), label));
            content = content.text_color(tokens.ink).text_right();
        }
        details = details.child(line.child(content.child(text!(id = ("detail-value", row), value))));
    }
    div()
        .id(("audio-stage", index))
        .w_full()
        .flex()
        .flex_shrink_0()
        .gap(px(12.))
        .child(marker)
        .child(details)
}

fn pair() -> Div {
    div().w_full().flex().flex_wrap().justify_between().gap_x(px(10.))
}
