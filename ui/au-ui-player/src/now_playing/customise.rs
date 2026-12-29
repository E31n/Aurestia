//! Customise applies changes as they are made. Only the choices scroll, so Done stays within reach.

use std::sync::Arc;

use au_ui_kit::controls::{ButtonVariants, SeekLook, Selectable as _, button, switch_only};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, WeakEntity, Window, div,
    linear_color_stop, linear_gradient, px, text,
};

use super::NowPlaying;
use super::layout::{BackgroundMode, Config, Hidden, SeekStyle};
use super::seek::Waveform;

pub(super) fn open(weak: WeakEntity<NowPlaying>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let panel = Panel {
            player: weak.clone(),
            tokens: *Tokens::get(cx),
            wide: window.viewport_size().width >= px(600.0),
        };
        let dialog = dialog.title(t!("now_playing.customise-title")).centered().w(px(656.0));
        let Some(player) = weak.upgrade() else { return dialog };
        let player = player.read(cx);
        let config = &player.config;
        dialog
            .child(
                v_flex()
                    .w_full()
                    .flex_shrink_0()
                    .gap(px(20.0))
                    .px(px(3.0))
                    .py(px(12.0))
                    .child(panel.seek(config, &player.waveform))
                    .child(panel.appearance(config))
                    .child(panel.elements(config)),
            )
            .footer(
                DialogFooter::new().pt(px(10.0)).child(
                    div().id("customise-done-slot").test_support().child(
                        button("customise-done", t!("now_playing.customise-done"))
                            .primary()
                            .w(px(92.0))
                            .h(px(36.0))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                ),
            )
    });
}

struct Panel {
    player: WeakEntity<NowPlaying>,
    tokens: Tokens,
    wide: bool,
}

impl Panel {
    fn pair(&self, left: impl IntoElement, right: impl IntoElement) -> Div {
        let row = div().w_full().flex().flex_shrink_0();
        if self.wide {
            row.gap(px(16.0))
                .child(div().flex_1().min_w_0().child(left))
                .child(div().flex_1().min_w_0().child(right))
        } else {
            row.flex_col().gap(px(8.0)).child(left).child(right)
        }
    }

    fn heading(&self, id: &'static str, title: SharedString) -> Div {
        div()
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(14.0))
            .text_color(self.tokens.ink)
            .child(text!(id = (ElementId::from(id), "heading"), title))
    }

    fn seek(&self, config: &Config, waveform: &Waveform) -> Div {
        // A design sample belongs only in the picker. The actual transport always uses measured peaks.
        let samples = waveform.samples().unwrap_or_else(|| {
            Arc::from([
                30, 78, 127, 58, 99, 190, 242, 164, 80, 123, 57, 36, 102, 208, 150, 95, 186, 220, 101, 43,
            ])
        });
        let mut section = self.choices(
            "customise-seek-look",
            t!("now_playing.opt-seek-look"),
            config.seek_look as usize,
            [
                (
                    t!("now_playing.seek-waveform"),
                    SeekLook::Waveform(samples).preview().into_any_element(),
                ),
                (t!("now_playing.seek-wave"), SeekLook::Wave.preview().into_any_element()),
                (t!("now_playing.seek-line"), SeekLook::Line.preview().into_any_element()),
            ],
            |view, index, cx| view.set_seek_look([SeekStyle::Waveform, SeekStyle::Wave, SeekStyle::Line][index], cx),
        );
        if config.seek_look != SeekStyle::Waveform || config.hidden.contains(&Hidden::Seek) {
            return section;
        }
        let note = h_flex()
            .gap(px(8.0))
            .text_size(px(12.0))
            .text_color(self.tokens.ink_muted);
        match waveform {
            Waveform::Unavailable(_) => {
                let weak = self.player.clone();
                section = section.child(
                    note.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text!(t!("now_playing.waveform-unavailable"))),
                    )
                    .child(div().id("customise-retry").test_support().child(
                        button("retry-waveform", t!("now_playing.waveform-retry")).on_click(move |_, window, cx| {
                            let _ = weak.update(cx, |view, cx| {
                                if matches!(view.waveform, Waveform::Unavailable(_)) {
                                    view.waveform = Waveform::Idle;
                                    cx.notify();
                                }
                            });
                            window.refresh();
                        }),
                    )),
                );
            }
            Waveform::Pending { .. } => section = section.child(note.child(text!(t!("now_playing.waveform-loading")))),
            _ => {}
        }
        section
    }

    fn appearance(&self, config: &Config) -> Div {
        let cover = self.choices(
            "customise-cover-size",
            t!("now_playing.opt-cover-size"),
            usize::from(config.cover_small),
            [
                (t!("now_playing.cover-large"), self.miniature(26.0, false)),
                (t!("now_playing.cover-small"), self.miniature(16.0, false)),
            ],
            |view, index, cx| view.set_cover_small(index == 1, cx),
        );
        let background = self.choices(
            "customise-background",
            t!("now_playing.opt-background"),
            usize::from(config.background == BackgroundMode::Plain),
            [
                (t!("now_playing.bg-blurred"), self.miniature(20.0, true)),
                (t!("now_playing.bg-plain"), self.miniature(20.0, false)),
            ],
            |view, index, cx| {
                view.set_background(
                    if index == 0 {
                        BackgroundMode::Blurred
                    } else {
                        BackgroundMode::Plain
                    },
                    cx,
                )
            },
        );
        v_flex()
            .gap(px(8.))
            .child(self.pair(cover, background))
            .child(self.toggle(
                "customise-stack",
                "customise-stack-slot",
                t!("now_playing.opt-stack"),
                config.stacked,
                NowPlaying::set_stacked,
            ))
    }

    fn miniature(&self, side: f32, blurred: bool) -> AnyElement {
        let t = self.tokens;
        let art = linear_gradient(125.0, linear_color_stop(t.accent, 0.0), linear_color_stop(t.viz3, 1.0));
        let mut scene = h_flex()
            .justify_center()
            .w(px(80.0))
            .max_w_full()
            .h(px(34.0))
            .rounded(px(6.0))
            .gap(px(7.0));
        scene = if blurred {
            scene.bg(linear_gradient(
                125.0,
                linear_color_stop(t.accent.opacity(0.48), 0.0),
                linear_color_stop(t.viz3.opacity(0.48), 1.0),
            ))
        } else {
            scene.bg(t.background)
        };
        scene
            .child(div().size(px(side)).rounded(px(4.0)).bg(art))
            .child(
                v_flex()
                    .gap(px(4.0))
                    .child(div().w(px(25.0)).h(px(3.0)).rounded_full().bg(t.ink))
                    .child(div().w(px(16.0)).h(px(2.0)).rounded_full().bg(t.ink_muted)),
            )
            .into_any_element()
    }

    fn choices<const N: usize>(
        &self,
        id: &'static str,
        title: SharedString,
        selected: usize,
        items: [(SharedString, AnyElement); N],
        choose: impl Fn(&mut NowPlaying, usize, &mut Context<NowPlaying>) + Copy + 'static,
    ) -> Div {
        let t = self.tokens;
        let mut row = h_flex()
            .id(id)
            .test_support()
            .role(Role::Group)
            .aria_label(title.clone())
            .w_full()
            .gap(px(8.0));
        for (index, (label, preview)) in items.into_iter().enumerate() {
            let weak = self.player.clone();
            let active = index == selected;
            let tile = Button::new((id, index))
                .ghost()
                .accessibility_label(label.clone())
                .selected(active)
                .toggled(active)
                .w_full()
                .h(px(78.0))
                .px(px(4.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(if active { t.accent } else { t.border })
                .bg(if active {
                    t.accent_soft_fill()
                } else {
                    t.pressable(0.06).into()
                })
                .text_color(if active { t.accent_soft_ink } else { t.ink })
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            h_flex()
                                .w_full()
                                .h(px(34.0))
                                .px(px(6.0))
                                .justify_center()
                                .child(preview),
                        )
                        .child(
                            div()
                                .max_w_full()
                                .truncate()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text!(label)),
                        ),
                )
                .on_click(move |_, window, cx| {
                    let _ = weak.update(cx, |view, cx| choose(view, index, cx));
                    window.refresh();
                });
            row = row.child(div().id(index).test_support().min_w_0().flex_1().child(tile));
        }
        v_flex()
            .w_full()
            .gap(px(10.0))
            .child(self.heading(id, title))
            .child(row)
    }

    fn elements(&self, config: &Config) -> Div {
        let mut rows = v_flex()
            .gap(px(8.0))
            .child(self.heading("customise-elements", t!("now_playing.customise-elements")));
        let element = |index: usize, part: Hidden| {
            self.toggle(
                ("customise-element", index),
                ("customise-element-slot", index),
                t!(part.label_key()),
                !config.hidden.contains(&part),
                move |view, on, cx| view.set_hidden(part, !on, cx),
            )
        };
        for (row, pair) in Hidden::ALL.chunks(2).enumerate() {
            let left = element(2 * row, pair[0]);
            rows = if let Some(&right) = pair.get(1) {
                rows.child(self.pair(left, element(2 * row + 1, right)))
            } else {
                rows.child(left)
            };
        }
        rows.child(self.pair(
            self.toggle(
                "customise-quality",
                "customise-quality-slot",
                t!("now_playing.opt-quality"),
                config.show_quality,
                NowPlaying::set_show_quality,
            ),
            self.toggle(
                "customise-visualiser",
                "customise-visualiser-slot",
                t!("now_playing.opt-visualiser"),
                config.show_visualiser,
                NowPlaying::set_show_visualiser,
            ),
        ))
    }

    fn toggle(
        &self,
        id: impl Into<ElementId>,
        slot: impl Into<ElementId>,
        label: SharedString,
        on: bool,
        change: impl Fn(&mut NowPlaying, bool, &mut Context<NowPlaying>) + Copy + 'static,
    ) -> Div {
        let weak = self.player.clone();
        let apply = move |next: bool, window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| change(view, next, cx));
            window.refresh();
        };
        let click = apply.clone();
        let id = id.into();
        h_flex()
            .w_full()
            .min_h(px(44.0))
            .gap(px(8.0))
            .px(px(12.0))
            .rounded(px(10.0))
            .bg(self.tokens.pressable(0.04))
            .child(
                div()
                    .id((id.clone(), "caption"))
                    .flex_1()
                    .min_w_0()
                    .py(px(10.0))
                    .cursor_pointer()
                    .text_size(px(14.0))
                    .child(text!(label.clone()))
                    .on_click(move |_, window, cx| click(!on, window, cx)),
            )
            .child(
                div()
                    .id(slot)
                    .test_support()
                    .flex_shrink_0()
                    .child(switch_only(id, label, on).on_change(move |next, window, cx| apply(*next, window, cx))),
            )
    }
}
