//! Non-interactive half-size illustrations. Only the launch buttons open a
//! floating window, so previewing never installs drag or position observers.

use au_contracts::engine::PlayStatus;
use au_ui_kit::controls::button;
use au_ui_kit::cover::cover;
use au_ui_kit::{IconName, Tokens, UiCx, follow_when, t};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, TestSupportExt as _, Window, div, px,
};

use super::{Style, place::dimensions, toggle};

pub(super) fn view(ui: UiCx, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        follow_when(
            &ui.engine.slices().playback,
            cx,
            |old, new| {
                old.status != new.status
                    || old.track.as_ref().and_then(|t| t.cover) != new.track.as_ref().and_then(|t| t.cover)
            },
            |_: &mut Launch, _, _| {},
        );
        Launch(ui)
    })
    .into()
}

struct Launch(UiCx);

impl Render for Launch {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let song = self.0.engine.slices().playback.borrow();
        let art = song.track.as_ref().and_then(|t| t.cover);
        let play = if matches!(song.status, PlayStatus::Playing | PlayStatus::Buffering) {
            IconName::Pause
        } else {
            IconName::Play
        };
        let mut previews = div().flex().items_end().flex_wrap().gap_3();
        for (tiny, id, preview, label) in [
            (false, "mini-standard", "mini-standard-preview", t!("mini.standard")),
            (true, "mini-tiny", "mini-tiny-preview", t!("mini.tiny")),
        ] {
            let ui = self.0.clone();
            let size = dimensions(Style::bar(tiny));
            let side = px(if tiny { 18. } else { 30. });
            let bar = div()
                .id(preview)
                .test_support()
                .w(size.width / 2.)
                .h(size.height / 2.)
                .flex()
                .flex_col()
                .flex_shrink_0()
                .overflow_hidden()
                .rounded(px(6.))
                .border_1()
                .border_color(tokens.border)
                .bg(tokens.surface)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .items_center()
                        .gap_1()
                        .px_1()
                        .child(cover(art, side))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .gap_1()
                                .child(div().w_full().h(px(3.)).rounded_full().bg(tokens.ink))
                                .child(
                                    div()
                                        .w(px(if tiny { 18. } else { 28. }))
                                        .h(px(2.))
                                        .rounded_full()
                                        .bg(tokens.ink_muted),
                                ),
                        )
                        .child(Icon::new(IconName::SkipPrevious).with_size(px(8.)))
                        .child(Icon::new(play).with_size(px(10.)))
                        .child(Icon::new(IconName::SkipNext).with_size(px(8.))),
                )
                .child(div().w(px(if tiny { 48. } else { 64. })).h(px(1.)).bg(tokens.accent));
            previews = previews.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .child(bar)
                    .child(button(id, label).on_click(move |_, _, cx| toggle(&ui, Style::bar(tiny), cx))),
            );
        }
        let ui = self.0.clone();
        let side = dimensions(Style::Artwork).width / 2.;
        let card = div()
            .id("mini-artwork-preview")
            .test_support()
            .relative()
            .size(side)
            .rounded(px(8.))
            .overflow_hidden()
            .child(cover(art, side))
            .child(super::bar::artwork_shade())
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .right(px(10.))
                    .bottom(px(10.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().w(px(86.)).h(px(5.)).rounded_full().bg(gpui_kit::white()))
                    .child(
                        div()
                            .w(px(54.))
                            .h(px(3.))
                            .rounded_full()
                            .bg(gpui_kit::white().opacity(0.65)),
                    )
                    .child(
                        div()
                            .mt_1()
                            .w_full()
                            .h(px(2.))
                            .bg(gpui_kit::white().opacity(0.25))
                            .child(div().w(px(48.)).h_full().bg(tokens.accent)),
                    ),
            );
        previews.child(div().flex().flex_col().items_center().gap_1().child(card).child(
            button("mini-artwork", t!("mini.artwork")).on_click(move |_, _, cx| toggle(&ui, Style::Artwork, cx)),
        ))
    }
}
