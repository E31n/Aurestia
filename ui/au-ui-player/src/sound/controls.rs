//! A single scrollable column for the page and the embedded settings view.

use au_contracts::engine::PlaybackIntent;
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, SliderState, button, slider, switch};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, text,
};

use super::{Sound, response_plot};

fn slider_row(
    state: &Entity<SliderState>,
    target: f32,
    label: SharedString,
    value: SharedString,
    window: &mut Window,
    cx: &mut Context<Sound>,
) -> AnyElement {
    if (state.read(cx).value().end() - target).abs() > 1e-4 {
        state.update(cx, |state, cx| state.set_value(target, window, cx));
    }
    let spoken = format!("{label}: {value}");
    h_flex()
        .w_full()
        .h(px(44.0))
        .gap_3()
        .child(div().w(px(88.0)).child(label))
        .child(
            // The words beside it, not the raw number of the slider, are what a screen reader should say.
            div().flex_1().min_w_0().child(slider(state, spoken)),
        )
        .child(
            div()
                .w(px(104.0))
                .text_right()
                .text_color(Tokens::get(cx).ink_muted)
                .child(value),
        )
        .into_any_element()
}

impl Sound {
    fn compare_button(&self, cx: &Context<Self>) -> AnyElement {
        button("sound-compare", t!("sound.compare"))
            .ghost()
            .small()
            .track_focus(&self.compare)
            .toggled(self.original_volume.is_some())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    view.compare.focus(window, cx);
                    view.begin_comparing(cx);
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|view, _, _, cx| view.stop_comparing(cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|view, _, _, cx| view.stop_comparing(cx)))
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    view.begin_comparing(cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_key_up(cx.listener(|view, event: &KeyUpEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    view.stop_comparing(cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    fn warning(&self, plot: &[(f32, f32)], cx: &Context<Self>) -> Option<AnyElement> {
        let peak = plot.iter().map(|&(_, db)| db).fold(0.0_f32, f32::max);
        if !self.enabled || peak < 0.01 {
            return None;
        }
        let gain = ((self.curve.preamp_db - peak) * 10.0).floor() / 10.0;
        let mut row = h_flex()
            .w_full()
            .flex_wrap()
            .gap_2()
            .text_color(Tokens::get(cx).warning)
            .child(text!(id = "sound-warning", t!("sound.clipping")));
        if gain >= -15.0 {
            row = row.child(
                button("sound-headroom", t!("sound.suggest", db = format!("{gain:.1}")))
                    .small()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.curve.preamp_db = gain;
                        view.edit(false, cx);
                    })),
            );
        } else {
            row = row.child(t!("sound.reduce"));
        }
        Some(row.into_any_element())
    }

    fn rows(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let gain = self.curve.preamp_db;
        let fade = if self.crossfade_ms == 0 {
            t!("sound.off")
        } else {
            t!(
                "sound.seconds",
                value = format!("{:.1}", self.crossfade_ms as f32 / 1000.0)
            )
        };
        let percent = format!("{:.0}", self.pan.abs() * 100.0);
        let pan = if self.pan.abs() < 0.005 {
            t!("sound.center")
        } else if self.pan < 0.0 {
            t!("sound.left", value = percent)
        } else {
            t!("sound.right", value = percent)
        };
        let pitch = if self.semitones == 0.0 {
            t!("sound.off")
        } else {
            t!("sound.semitones", value = format!("{:+.0}", self.semitones))
        };
        v_flex()
            .w_full()
            .gap_1()
            .child(slider_row(
                &self.gain,
                gain,
                t!("sound.gain"),
                t!("sound.db", value = format!("{gain:+.1}")),
                window,
                cx,
            ))
            .child(slider_row(
                &self.crossfade,
                self.crossfade_ms as f32,
                t!("sound.crossfade"),
                fade,
                window,
                cx,
            ))
            .children((self.crossfade_ms > 0).then(|| {
                h_flex().w_full().min_h(px(44.0)).child(
                    switch(
                        "sound-crossfade-on-skip",
                        t!("sound.crossfade-on-skip"),
                        self.previous.crossfade_on_skip,
                    )
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        view.previous.crossfade_on_skip = *on;
                        view.send(PlaybackIntent::SetCrossfadeOnSkip { on: *on }, false, cx);
                    })),
                )
            }))
            .child(
                h_flex().w_full().min_h(px(44.0)).child(
                    switch(
                        "sound-fade-on-pause",
                        t!("sound.fade-on-pause"),
                        self.previous.fade_on_pause,
                    )
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        view.previous.fade_on_pause = *on;
                        view.send(PlaybackIntent::SetFadeOnPause { on: *on }, false, cx);
                    })),
                ),
            )
            .child(slider_row(
                &self.balance,
                self.pan,
                t!("sound.balance"),
                pan,
                window,
                cx,
            ))
            .child(slider_row(
                &self.speed,
                self.tempo.log2(),
                t!("sound.speed"),
                t!("sound.times", value = format!("{:.2}", self.tempo)),
                window,
                cx,
            ))
            .child(slider_row(
                &self.pitch,
                self.semitones,
                t!("sound.pitch"),
                pitch,
                window,
                cx,
            ))
            .child(
                h_flex().w_full().min_h(px(44.0)).child(
                    switch(
                        "sound-skip-silence",
                        t!("sound.skip-silence"),
                        self.previous.skip_silence,
                    )
                    .on_change(cx.listener(|view, on: &bool, _, cx| {
                        view.previous.skip_silence = *on;
                        view.send(PlaybackIntent::SetSkipSilence { on: *on }, false, cx);
                    })),
                ),
            )
            .child(h_flex().w_full().min_h(px(44.0)).child(
                switch("sound-mono", t!("sound.mono"), self.previous.mono).on_change(cx.listener(
                    |view, on: &bool, _, cx| {
                        view.previous.mono = *on;
                        view.send(PlaybackIntent::SetMono { on: *on }, false, cx);
                    },
                )),
            ))
            .into_any_element()
    }
}

impl Render for Sound {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = *Tokens::get(cx);
        let plot = response_plot(&self.curve, self.rate());
        let warning = self.warning(&plot, cx);
        // Drawn without the overall gain, so the line runs through its handles.
        let shape = plot.iter().map(|&(hz, db)| (hz, db - self.curve.preamp_db)).collect();
        let switch = switch("sound-enabled", t!("sound.eq"), self.enabled).on_change(cx.listener(
            |view, enabled: &bool, _, cx| {
                view.enabled = *enabled;
                let curve = enabled.then(|| view.curve.clone());
                view.send(PlaybackIntent::SetEq { curve }, false, cx);
            },
        ));
        let mut tools = h_flex()
            .w_full()
            .flex_wrap()
            .gap_3()
            .child(switch)
            .child(self.presets(cx));
        if self.enabled {
            tools = tools.child(self.compare_button(cx));
        }
        tools = tools.child(self.actions(cx)).flex_shrink_0();
        let page = v_flex()
            .w_full()
            .max_w(px(860.0))
            .gap_3()
            .py(px(24.0))
            .flex_shrink_0()
            .child(self.profile_bar(cx))
            .child(self.graph(shape, window, cx))
            .child(tools)
            .children(self.form_view(cx))
            .children(warning)
            .child(self.rows(window, cx));
        v_flex()
            .id("sound-page")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .items_center()
            .bg(t.background)
            .text_color(t.ink)
            .text_size(px(14.0))
            .px(px(16.0))
            .child(page)
    }
}
