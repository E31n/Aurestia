//! Each preview is the entire button. Previews never open their own windows
//! or attach drag, seek, or position observers to the Settings window.
use au_contracts::engine::PlayStatus;
use au_contracts::ids::CoverId;
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _};
use au_ui_kit::cover::cover;
use au_ui_kit::{IconName, Tokens, UiCx, follow_when, t, type_size};
use gpui_kit::component::button::{Button, ButtonCustomVariant};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AnyView, App, AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, TestSupportExt as _, Window, div, px, relative, text,
};

use super::{Floating, Style, place::dimensions, toggle};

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
        cx.observe_global::<Floating>(|_, cx| cx.notify()).detach();
        follow_when(
            &ui.engine.slices().settings,
            cx,
            |a, b| a.ui::<String>(Style::KEY) != b.ui::<String>(Style::KEY),
            |_: &mut Launch, _, _| {},
        );
        Launch(ui)
    })
    .into()
}

struct Launch(UiCx);

impl Render for Launch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let song = self.0.engine.slices().playback.borrow();
        let art = song.track.as_ref().and_then(|track| track.cover);
        let playing = matches!(song.status, PlayStatus::Playing | PlayStatus::Buffering);
        let current = cx.try_global::<Floating>().map(|popup| popup.style);
        let preferred = current.unwrap_or_else(|| Style::preferred(&self.0));
        let width = f32::from(window.viewport_size().width);
        let stacked = width < 680.;
        let horizontal = stacked && width >= 420.;
        let mut row = div()
            .id("mini-styles")
            .test_support()
            .w_full()
            .min_w_0()
            .flex()
            .gap(px(12.));
        if stacked {
            row = row.flex_col();
        }
        for (style, id, label) in [
            (Style::Standard, "mini-standard", t!("mini.standard")),
            (Style::Tiny, "mini-tiny", t!("mini.tiny")),
            (Style::Artwork, "mini-artwork", t!("mini.artwork")),
        ] {
            let active = current == Some(style);
            let selected = preferred == style;
            let state = if active {
                t!("mini.open-now")
            } else {
                t!("mini.next-open")
            };
            let size = dimensions(style);
            let dimensions = format!("{:.0} × {:.0}", f32::from(size.width), f32::from(size.height));
            let ink = if active { tokens.accent_soft_ink } else { tokens.ink };
            let indicator = if selected {
                Icon::new(IconName::CheckCircle)
                    .with_size(px(19.))
                    .text_color(if active { ink } else { tokens.accent })
                    .into_any_element()
            } else {
                div()
                    .size(px(16.))
                    .rounded_full()
                    .border_1()
                    .border_color(tokens.ink_muted.opacity(0.55))
                    .into_any_element()
            };
            let caption = div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .px(px(5.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(ink)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(type_size(15.))
                                .child(label.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(if active { ink.opacity(0.86) } else { tokens.ink_muted })
                                .child(text!(if selected {
                                    format!("{dimensions} · {state}")
                                } else {
                                    dimensions
                                })),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(indicator),
                );
            let preview = match style {
                Style::Artwork => artwork(&tokens, art, if horizontal { 74. } else { 96. }),
                _ => strip(style == Style::Tiny, &tokens, art, playing),
            };
            let stage = div()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .bg(tokens.background)
                .rounded(px(8.))
                .child(preview);
            let body = div().size_full().min_w_0().flex().gap(px(10.));
            let body = if horizontal {
                body.items_center()
                    .child(stage.w(px(180.)).h_full().flex_shrink_0())
                    .child(caption.flex_1())
            } else {
                body.flex_col()
                    .child(stage.w_full().flex_1().min_h_0())
                    .child(caption.w_full().flex_shrink_0())
            };
            let base = tokens.pressable(0.055);
            let hover = if active {
                tokens.accent_soft
            } else {
                tokens.pressable(0.095)
            };
            let variant = ButtonCustomVariant::new(cx).foreground(ink).hover(hover).active(hover);
            let ui = self.0.clone();
            let control = Button::new(id)
                .custom(variant)
                .selected(selected)
                .toggled(active)
                .accessibility_label(if selected {
                    format!("{label}, {state}").into()
                } else {
                    label
                })
                .w_full()
                .h(px(if horizontal { 104. } else { 184. }))
                .p(px(9.))
                .rounded(px(14.))
                .border_1()
                .border_color(if selected { tokens.accent } else { tokens.border })
                .bg(if active { tokens.accent_soft_fill() } else { base.into() })
                .child(body)
                .on_click(move |_, _, cx| toggle(&ui, style, cx));
            let slot = div().min_w_0().child(control);
            row = row.child(if stacked { slot.w_full() } else { slot.flex_1() });
        }
        row
    }
}

fn strip(tiny: bool, tokens: &Tokens, art: Option<CoverId>, playing: bool) -> AnyElement {
    let size = dimensions(Style::bar(tiny));
    let side = px(if tiny { 18. } else { 30. });
    let play = if playing { IconName::Pause } else { IconName::Play };
    div()
        .id(if tiny {
            "mini-tiny-preview"
        } else {
            "mini-standard-preview"
        })
        .test_support()
        .w(size.width / 2.)
        .max_w_full()
        .h(size.height / 2.)
        .flex()
        .flex_col()
        .overflow_hidden()
        .rounded(px(6.))
        .bg(tokens.pressable(0.10))
        .text_color(tokens.ink)
        .px(px(if tiny { 5. } else { 7. }))
        .pb(px(3.))
        .child(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .child(cover(art, side).round(px(4.)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .flex_1()
                        .gap(px(4.))
                        .child(div().w_full().h(px(3.)).rounded_full().bg(tokens.ink))
                        .child(div().w(relative(0.60)).h(px(2.)).rounded_full().bg(tokens.ink_muted)),
                )
                .child(Icon::new(IconName::SkipPrevious).with_size(px(8.)))
                .child(Icon::new(play).with_size(px(10.)))
                .child(Icon::new(IconName::SkipNext).with_size(px(8.))),
        )
        .child(progress(tokens))
        .into_any_element()
}

fn progress(tokens: &Tokens) -> impl IntoElement + use<> {
    div()
        .w_full()
        .h(px(2.))
        .rounded_full()
        .bg(tokens.ink.opacity(0.18))
        .child(div().w(relative(0.42)).h_full().rounded_full().bg(tokens.accent_fill()))
}

fn artwork(tokens: &Tokens, art: Option<CoverId>, side: f32) -> AnyElement {
    div()
        .id("mini-artwork-preview")
        .test_support()
        .relative()
        .size(px(side))
        .rounded(px(6.))
        .overflow_hidden()
        .bg(tokens.surface)
        .child(cover(art, px(side)).round(px(6.)))
        .child(super::bar::artwork_shade(tokens, 6.))
        .child(
            div()
                .absolute()
                .left(px(7.))
                .right(px(7.))
                .bottom(px(6.))
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().w(relative(0.72)).h(px(4.)).rounded_full().bg(tokens.ink))
                .child(div().w(relative(0.46)).h(px(2.)).rounded_full().bg(tokens.ink_muted))
                .child(progress(tokens)),
        )
        .into_any_element()
}
