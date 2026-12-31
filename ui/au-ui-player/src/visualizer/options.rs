//! What can be changed about a style. It lies over a corner, so that the picture shows every change at once.

use au_ui_kit::backdrop::{ColorStyle, visualizer_colors};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, SliderEvent, SliderState, button, icon_button, segmented, slider,
    slider_state, switch,
};
use au_ui_kit::visualizer::{Kind, Part};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, Window, div, px,
    text,
};

use super::Visualizer;
use super::controls::pill_shadow;
use super::prefs::Setup;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Amount {
    Bars,
    Gain,
    Thickness,
    Length,
    Rounding,
    TipSize,
    Hole,
    ArtGap,
}

impl Amount {
    const ALL: [Self; 8] = [
        Self::Bars,
        Self::Gain,
        Self::Thickness,
        Self::Length,
        Self::Rounding,
        Self::TipSize,
        Self::Hole,
        Self::ArtGap,
    ];

    /// The least, the most, and the step.
    fn range(self) -> (f32, f32, f32) {
        match self {
            Self::Bars => (8.0, 128.0, 1.0),
            Self::Gain => (30.0, 250.0, 5.0),
            Self::Thickness => (10.0, 200.0, 5.0),
            Self::Length => (20.0, 150.0, 5.0),
            Self::Rounding => (0.0, 100.0, 5.0),
            Self::TipSize => (50.0, 400.0, 10.0),
            Self::Hole => (40.0, 160.0, 5.0),
            Self::ArtGap => (0.0, 100.0, 5.0),
        }
    }

    fn get(self, setup: &Setup, style: Kind) -> f32 {
        let look = &setup.look;
        f32::from(match self {
            Self::Bars => u16::from(setup.bars),
            Self::Gain => setup.gain,
            Self::Thickness => look.thickness,
            Self::Length => look.length,
            Self::Rounding => look.rounding,
            Self::TipSize => look.tip_size,
            Self::Hole => look.hole,
            Self::ArtGap => setup.gap(style),
        })
    }

    fn set(self, setup: &mut Setup, value: f32) {
        let (low, high, step) = self.range();
        let value = ((value / step).round() * step).clamp(low, high) as u16;
        let look = &mut setup.look;
        match self {
            Self::Bars => setup.bars = value as u8,
            Self::Gain => setup.gain = value,
            Self::Thickness => look.thickness = value,
            Self::Length => look.length = value,
            Self::Rounding => look.rounding = value,
            Self::TipSize => look.tip_size = value,
            Self::Hole => look.hole = value,
            Self::ArtGap => setup.art_gap = Some(value),
        }
    }

    fn label(self) -> SharedString {
        match self {
            Self::Bars => t!("visualizer.bars-count"),
            Self::Gain => t!("visualizer.sensitivity"),
            Self::Thickness => t!("visualizer.thickness"),
            Self::Length => t!("visualizer.length"),
            Self::Rounding => t!("visualizer.rounding"),
            Self::TipSize => t!("visualizer.tip-size"),
            Self::Hole => t!("visualizer.hole"),
            Self::ArtGap => t!("visualizer.art-gap"),
        }
    }
}

pub(super) struct Options {
    pub(super) focus: FocusHandle,
    scroll: gpui_kit::ScrollHandle,
    sliders: Vec<(Amount, Entity<SliderState>)>,
    _changes: Vec<Subscription>,
}

impl Options {
    fn new(style: Kind, setup: &Setup, cx: &mut Context<Visualizer>) -> Self {
        let sliders: Vec<_> = Amount::ALL
            .into_iter()
            .map(|amount| {
                let (low, high, _) = amount.range();
                (amount, slider_state(low, high, amount.get(setup, style), cx))
            })
            .collect();
        let changes = sliders
            .iter()
            .map(|(amount, state)| {
                let amount = *amount;
                cx.subscribe(state, move |view, _, event: &SliderEvent, cx| {
                    let (value, done) = match event {
                        SliderEvent::Change(value) => (value.end(), false),
                        SliderEvent::Release(value) => (value.end(), true),
                    };
                    view.change(done, cx, |setup| amount.set(setup, value));
                })
            })
            .collect();
        Self {
            focus: cx.focus_handle(),
            scroll: gpui_kit::ScrollHandle::new(),
            sliders,
            _changes: changes,
        }
    }
}

impl Visualizer {
    pub(super) fn toggle_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choosing = false;
        self.options = if self.options.is_some() {
            None
        } else {
            let options = Options::new(self.style, &self.prefs.setup(self.style), cx);
            options.focus.focus(window, cx);
            Some(options)
        };
        self.reveal(window, cx);
        cx.notify();
    }

    /// Shows the change, and keeps it once the finger has let go.
    fn change(&mut self, done: bool, cx: &mut Context<Self>, change: impl FnOnce(&mut Setup)) {
        let before = self.prefs.setup(self.style);
        let mut setup = before.clone();
        change(&mut setup);
        if setup != before {
            self.prefs.set_up(self.style, Some(setup));
            self.unsaved = true;
            cx.notify();
        }
        if done && std::mem::take(&mut self.unsaved) {
            self.save();
        }
    }

    fn amount(&self, amount: Amount, setup: &Setup, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let state = self.options.as_ref()?.sliders.iter().find(|(of, _)| *of == amount)?;
        let state = state.1.clone();
        let target = amount.get(setup, self.style);
        // Another style, or the same as in the beginning. While a finger moves it, the value is rounded.
        if (state.read(cx).value().end() - target).abs() > amount.range().2 * 0.5 {
            state.update(cx, |state, cx| state.set_value(target, window, cx));
        }
        let label = amount.label();
        let value: SharedString = if amount == Amount::Bars {
            target.to_string().into()
        } else {
            t!("visualizer.percent", value = target.to_string())
        };
        let spoken = format!("{label}: {value}");
        let muted = Tokens::get(cx).ink_muted;
        Some(
            h_flex()
                .w_full()
                .h(px(34.0))
                .gap_3()
                .child(div().w(px(92.0)).flex_shrink_0().child(text!(label)))
                .child(div().flex_1().min_w_0().child(slider(&state, spoken)))
                .child(
                    div()
                        .w(px(44.0))
                        .flex_shrink_0()
                        .text_right()
                        .text_color(muted)
                        .child(text!(value)),
                )
                .into_any_element(),
        )
    }

    fn part(&self, part: Part, setup: &Setup, cx: &mut Context<Self>) -> Option<AnyElement> {
        let look = &setup.look;
        let (id, label, on) = match part {
            Part::Segments => ("visualizer-segments", t!("visualizer.segments"), look.segments),
            Part::Tips if self.style == Kind::Ring => ("visualizer-tips", t!("visualizer.outline"), look.tips),
            Part::Tips => ("visualizer-tips", t!("visualizer.tips"), look.tips),
            Part::Echo => ("visualizer-echo", t!("visualizer.echo"), look.echo),
            Part::Flip => ("visualizer-flip", t!("visualizer.flip"), look.flip),
            Part::Centred => ("visualizer-centred", t!("visualizer.centred"), look.centred),
            Part::Fade => ("visualizer-fade", t!("visualizer.fade"), look.fade),
            _ => return None,
        };
        let switch = switch(id, label, on).on_change(cx.listener(move |view, on: &bool, _, cx| {
            let on = *on;
            view.change(true, cx, |setup| {
                let look = &mut setup.look;
                match part {
                    Part::Segments => look.segments = on,
                    Part::Tips => look.tips = on,
                    Part::Echo => look.echo = on,
                    Part::Flip => look.flip = on,
                    Part::Centred => look.centred = on,
                    Part::Fade => look.fade = on,
                    _ => {}
                }
            });
        }));
        Some(h_flex().w_full().h(px(34.0)).child(switch).into_any_element())
    }

    fn palettes(&self, cx: &Context<Self>) -> impl gpui_kit::IntoElement + use<> {
        let tokens = Tokens::get(cx);
        let chosen = self.prefs.color_style;
        let mut choices = h_flex().w_full().gap_1();
        let mut current = SharedString::default();
        for style in ColorStyle::ALL {
            let (id, label) = match style {
                ColorStyle::Tonal => ("tonal", t!("visualizer.tonal")),
                ColorStyle::Vibrant => ("vibrant", t!("visualizer.vibrant")),
                ColorStyle::Expressive => ("expressive", t!("visualizer.expressive")),
                ColorStyle::Faithful => ("faithful", t!("visualizer.faithful")),
                ColorStyle::Mono => ("mono", t!("visualizer.mono")),
            };
            if style == chosen {
                current = label.clone();
            }
            let [a, b, c, _] = visualizer_colors(style, cx);
            let sample = h_flex()
                .w_full()
                .h(px(16.))
                .rounded(px(6.))
                .overflow_hidden()
                .children([a, b, c].map(|color| div().flex_1().h_full().bg(color)));
            let choice = Button::new(("visualizer-palette", style as usize))
                .ghost()
                .accessibility_label(label.clone())
                .tooltip(label)
                .toggled(style == chosen)
                .aria_selected(style == chosen)
                .w_full()
                .h(px(34.))
                .px(px(5.))
                .rounded(px(10.))
                .border_1()
                .border_color(if style == chosen { tokens.ink } else { tokens.border })
                .child(sample)
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.prefs.color_style != style {
                        view.prefs.color_style = style;
                        view.save();
                        cx.notify();
                    }
                }));
            choices = choices.child(div().id(id).test_support().flex_1().min_w_0().child(choice));
        }
        v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_1()
            .py_1()
            .child(
                h_flex()
                    .w_full()
                    .justify_between()
                    .child(text!(t!("visualizer.palette")))
                    .child(div().text_color(tokens.ink_muted).child(text!(current))),
            )
            .child(choices)
    }

    pub(super) fn options_panel(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let options = self.options.as_ref()?;
        let tokens = *Tokens::get(cx);
        let setup = self.prefs.setup(self.style);
        let colours = segmented(
            "visualizer-colours",
            t!("visualizer.colours"),
            [t!("visualizer.gradient"), t!("visualizer.single-colour")],
            usize::from(!self.gradient),
        )
        .on_choose({
            let view = cx.weak_entity();
            move |index, _, cx| {
                let _ = view.update(cx, |view, cx| {
                    let gradient = index == 0;
                    if view.gradient != gradient {
                        view.gradient = gradient;
                        super::prefs::save_gradient(view.ui.engine.as_ref(), gradient);
                        cx.notify();
                    }
                });
            }
        });
        let mut rows = v_flex().w_full().flex_shrink_0().child(self.palettes(cx)).child(
            h_flex()
                .w_full()
                .flex_wrap()
                .justify_between()
                .gap_1()
                .py_1()
                .child(text!(t!("visualizer.colours")))
                .child(colours),
        );
        rows = rows.children(self.amount(Amount::Gain, &setup, window, cx));
        for part in self.style.parts() {
            let amount = match part {
                Part::Bars => Some(Amount::Bars),
                Part::Thickness => Some(Amount::Thickness),
                Part::Length => Some(Amount::Length),
                Part::Rounding => Some(Amount::Rounding),
                Part::Hole => Some(Amount::Hole),
                Part::Tips if setup.look.tips => Some(Amount::TipSize),
                _ => None,
            };
            rows = rows
                .children(self.part(*part, &setup, cx))
                .children(amount.and_then(|amount| self.amount(amount, &setup, window, cx)));
        }
        if self.style.around_art() {
            rows = rows.children(self.amount(Amount::ArtGap, &setup, window, cx)).child(
                h_flex().w_full().h(px(34.0)).child(
                    switch("visualizer-rotate", t!("visualizer.rotate"), setup.rotate).on_change(cx.listener(
                        |view, on: &bool, _, cx| {
                            let on = *on;
                            view.change(true, cx, |setup| setup.rotate = on);
                        },
                    )),
                ),
            );
        }
        rows = rows.child(
            h_flex().w_full().h(px(34.0)).child(
                switch(
                    "visualizer-blurred-background",
                    t!("visualizer.blurred-background"),
                    self.prefs.blurred_background,
                )
                .on_change(cx.listener(|view, on: &bool, window, cx| {
                    view.set_blurred_background(*on, window, cx);
                })),
            ),
        );
        let visibility = v_flex()
            .w_full()
            .flex_shrink_0()
            .py_1()
            .child(
                h_flex().w_full().h(px(34.0)).child(
                    switch(
                        "visualizer-watermark-toggle",
                        t!("visualizer.watermark"),
                        self.prefs.watermark,
                    )
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        view.prefs.watermark = *on;
                        view.save();
                        cx.notify();
                    })),
                ),
            )
            .child(
                div()
                    .text_color(tokens.ink_muted)
                    .child(text!(t!("visualizer.fullscreen-options"))),
            )
            .child(
                h_flex().w_full().h(px(34.0)).child(
                    switch(
                        "visualizer-keep-playback",
                        t!("visualizer.keep-playback"),
                        self.prefs.keep_playback,
                    )
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        view.prefs.keep_playback = *on;
                        view.save();
                        cx.notify();
                    })),
                ),
            );
        Some(
            div()
                .id("visualizer-options-panel")
                .test_support()
                .track_focus(&options.focus)
                .occlude()
                .flex()
                .flex_col()
                .w_full()
                .min_h_0()
                .p(px(16.0))
                .bg(tokens.sheet_strong)
                .border_1()
                .border_color(tokens.sheet_edge)
                .rounded(px(20.0))
                .shadow(pill_shadow(&tokens))
                .text_size(px(13.0))
                .child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .pb(px(6.0))
                        .justify_between()
                        .child(
                            button("visualizer-reset", t!("visualizer.reset"))
                                .ghost()
                                .disabled(self.prefs.is_usual(self.style))
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.prefs.set_up(view.style, None);
                                    view.save();
                                    cx.notify();
                                })),
                        )
                        .child(
                            icon_button(
                                "visualizer-options-close",
                                IconName::CloseCircle,
                                t!("visualizer.options-close"),
                            )
                            .on_click(cx.listener(|view, _, window, cx| view.toggle_options(window, cx))),
                        ),
                )
                .child(
                    v_flex()
                        .relative()
                        .min_h_0()
                        .w_full()
                        .child(
                            v_flex()
                                .id("visualizer-options-scroll")
                                .min_h_0()
                                .w_full()
                                .pr(px(8.0))
                                .overflow_y_scroll()
                                .track_scroll(&options.scroll)
                                .child(visibility)
                                .child(rows),
                        )
                        .vertical_scrollbar(&options.scroll),
                )
                .into_any_element(),
        )
    }
}
