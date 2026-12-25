//! The Customise dialog opened from More -> Customise.

use au_ui_kit::Tokens;
use au_ui_kit::controls::{ButtonVariants, button, segmented, switch};
use au_ui_kit::t;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::{
    App, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, TestSupportExt as _,
    WeakEntity, Window, div, px, text,
};

use super::NowPlaying;
use super::layout::{BackgroundMode, Hidden, SeekStyle};

/// Opens a centered dialog where the user can show or hide optional player elements and pick cover/background style.
pub(super) fn open(weak: WeakEntity<NowPlaying>, window: &mut Window, cx: &mut App) {
    let read_for_content = weak.clone();
    window.open_dialog(cx, move |dialog, _window, _cx| {
        let weak_content = read_for_content.clone();
        dialog
            .title(t!("now_playing.customise-title"))
            .centered()
            .w(px(380.0))
            .content(move |content, _window, cx| {
                let Some(entity) = weak_content.upgrade() else {
                    return content;
                };
                let config = entity.read(cx).config.clone();
                let tokens = *Tokens::get(cx);

                let weak_quality = weak_content.clone();
                let quality_row = switch_row(
                    "customise-quality",
                    "customise-quality-slot",
                    t!("now_playing.opt-quality"),
                    config.show_quality,
                    move |on, window, cx| {
                        let _ = weak_quality.update(cx, |view, cx| view.set_show_quality(*on, cx));
                        window.refresh();
                    },
                );

                let weak_viz = weak_content.clone();
                let viz_row = switch_row(
                    "customise-visualiser",
                    "customise-visualiser-slot",
                    t!("now_playing.opt-visualiser"),
                    config.show_visualiser,
                    move |on, window, cx| {
                        let _ = weak_viz.update(cx, |view, cx| view.set_show_visualiser(*on, cx));
                        window.refresh();
                    },
                );

                let weak_cover_size = weak_content.clone();
                let cover_size = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(t!("now_playing.opt-cover-size"))),
                    )
                    .child(
                        segmented(
                            "customise-cover-size",
                            t!("now_playing.opt-cover-size"),
                            [t!("now_playing.cover-large"), t!("now_playing.cover-small")],
                            usize::from(config.cover_small),
                        )
                        .on_choose(move |index, window, cx| {
                            let _ = weak_cover_size.update(cx, |view, cx| view.set_cover_small(index == 1, cx));
                            window.refresh();
                        }),
                    );

                let weak_seek = weak_content.clone();
                let seek_look = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(t!("now_playing.opt-seek-look"))),
                    )
                    .child(
                        segmented(
                            "customise-seek-look",
                            t!("now_playing.opt-seek-look"),
                            [
                                t!("now_playing.seek-waveform"),
                                t!("now_playing.seek-wave"),
                                t!("now_playing.seek-line"),
                            ],
                            config.seek_look as usize,
                        )
                        .on_choose(move |index, window, cx| {
                            let look = match index {
                                0 => SeekStyle::Waveform,
                                1 => SeekStyle::Wave,
                                _ => SeekStyle::Line,
                            };
                            let _ = weak_seek.update(cx, |view, cx| view.set_seek_look(look, cx));
                            window.refresh();
                        }),
                    );

                let weak_bg = weak_content.clone();
                let bg_choice = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(t!("now_playing.opt-background"))),
                    )
                    .child(
                        segmented(
                            "customise-background",
                            t!("now_playing.opt-background"),
                            [t!("now_playing.bg-blurred"), t!("now_playing.bg-plain")],
                            usize::from(config.background == BackgroundMode::Plain),
                        )
                        .on_choose(move |index, window, cx| {
                            let mode = if index == 1 {
                                BackgroundMode::Plain
                            } else {
                                BackgroundMode::Blurred
                            };
                            let _ = weak_bg.update(cx, |view, cx| view.set_background(mode, cx));
                            window.refresh();
                        }),
                    );

                let mut elements = div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(tokens.border)
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(t!("now_playing.customise-elements"))),
                    );
                for (index, element) in Hidden::ALL.into_iter().enumerate() {
                    let showing = !config.hidden.contains(&element);
                    let weak_el = weak_content.clone();
                    elements = elements.child(switch_row(
                        ("customise-element", index),
                        ("customise-element-slot", index),
                        t!(element.label_key()),
                        showing,
                        move |on, window, cx| {
                            let _ = weak_el.update(cx, |view, cx| view.set_hidden(element, !*on, cx));
                            window.refresh();
                        },
                    ));
                }

                content
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(quality_row)
                    .child(viz_row)
                    .child(cover_size)
                    .child(seek_look)
                    .child(bg_choice)
                    .child(elements)
            })
            .footer(
                DialogFooter::new().child(
                    button("customise-done", t!("now_playing.customise-done"))
                        .primary()
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

fn switch_row(
    id: impl Into<gpui_kit::ElementId>,
    slot_id: impl Into<gpui_kit::ElementId>,
    label: gpui_kit::SharedString,
    on: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div().w_full().flex().items_center().justify_between().child(
        div()
            .id(slot_id)
            .test_support()
            .flex()
            .items_center()
            .child(switch(id, label, on).on_change(on_change)),
    )
}
