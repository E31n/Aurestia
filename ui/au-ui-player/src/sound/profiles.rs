//! Output memory, presets and the optional headphone catalogue.

use au_contracts::audio::GainMode;
use au_contracts::engine::{EqOrigin, EqProfile, HeadphoneHit, Intent, Query, QueryResult, SoundIntent};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconName, IconSized as _, Selectable as _, button, field, icon_button,
};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Focusable as _, FontWeight, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px, text,
};

use super::Sound;

pub(super) enum Form {
    Save,
    Search(Vec<HeadphoneHit>, Option<SharedString>),
}

fn title(profile: &EqProfile) -> SharedString {
    if matches!(profile.origin, EqOrigin::Builtin) {
        match profile.name.as_str() {
            "flat" => return t!("sound.flat"),
            "bass" => return t!("sound.bass"),
            "vocal" => return t!("sound.vocal"),
            "treble" => return t!("sound.treble"),
            "loudness" => return t!("sound.loudness"),
            _ => {}
        }
    }
    profile.name.clone().into()
}

impl Sound {
    fn dispatch(&mut self, intent: SoundIntent, cx: &mut Context<Self>) {
        self.restore();
        self.flush();
        self.ui.engine.dispatch(Intent::Sound(intent));
        self.close_form(cx);
    }

    pub(super) fn profile_bar(&self, cx: &Context<Self>) -> AnyElement {
        let t = *Tokens::get(cx);
        let play = self.ui.engine.slices().playback.borrow();
        let sound = self.ui.engine.slices().sound.borrow();
        let Some(device) = &play.output else {
            return div()
                .text_color(t.ink_muted)
                .child(t!("sound.default"))
                .into_any_element();
        };
        let saved = sound.devices.iter().find(|p| p.device == device.key);
        let summary = if let Some(profile) = saved {
            let mut parts = Vec::new();
            if let Some(eq) = profile.eq.and_then(|id| sound.eq_profiles.iter().find(|p| p.id == id)) {
                parts.push(title(eq).to_string());
            }
            if let Some(mode) = &profile.gain_mode {
                parts.push(
                    match mode {
                        GainMode::Album => t!("sound.album"),
                        GainMode::Track => t!("sound.track"),
                        GainMode::Auto => t!("sound.auto"),
                        _ => t!("sound.gain-off"),
                    }
                    .to_string(),
                );
            }
            if let Some(volume) = profile.volume {
                parts.push(t!("sound.volume", value = format!("{:.0}", volume * 100.0)).to_string());
            }
            if parts.is_empty() {
                t!("sound.saved")
            } else {
                t!("sound.details", values = parts.join(" · "))
            }
        } else {
            t!("sound.unsaved")
        };
        let key = device.key.clone();
        let mut actions = h_flex().gap_1().flex_wrap().child(
            button("sound-keep", t!("sound.keep"))
                .ghost()
                .text_color(t.ink_muted)
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.dispatch(SoundIntent::SaveDevice { device: key.clone() }, cx);
                })),
        );
        if saved.is_some() {
            let key = device.key.clone();
            actions = actions.child(
                button("sound-forget", t!("sound.forget"))
                    .ghost()
                    .text_color(t.ink_muted)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.dispatch(SoundIntent::ForgetDevice { device: key.clone() }, cx);
                    })),
            );
        }
        h_flex()
            .w_full()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .child(
                v_flex()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(text!(id = "sound-output", device.name.clone())),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(t.ink_muted)
                            .child(text!(id = "sound-saved", summary)),
                    ),
            )
            .child(actions)
            .into_any_element()
    }

    pub(super) fn presets(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let sound = self.ui.engine.slices().sound.borrow();
        // Put each preset in the wrapping toolbar so no chip is hidden behind its neighbours.
        let mut presets = Vec::with_capacity(sound.eq_profiles.len());
        for (i, profile) in sound.eq_profiles.iter().enumerate() {
            let curve = profile.curve.clone();
            let chosen = self.enabled && self.curve == curve;
            let name = title(profile);
            presets.push(
                button(("sound-preset", i), name.clone())
                    .tooltip(name)
                    .outline()
                    .rounded(px(999.))
                    .max_w_full()
                    .min_h(px(36.))
                    .selected(chosen)
                    .toggled(chosen)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.curve = curve.clone();
                        view.edit(false, cx);
                    }))
                    .into_any_element(),
            );
        }
        presets
    }

    fn show(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.form = Some(form);
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
        self.input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn close_form(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        self.form = None;
        cx.notify();
    }

    pub(super) fn actions(&self, cx: &Context<Self>) -> AnyElement {
        h_flex()
            .flex_shrink_0()
            .gap_2()
            .child(
                icon_button("sound-save", IconName::Diskette, t!("sound.save"))
                    .sized(px(40.), px(20.))
                    .on_click(cx.listener(|view, _, window, cx| view.show(Form::Save, window, cx))),
            )
            .child(
                icon_button(
                    "sound-headphones",
                    IconName::HeadphonesRoundSound,
                    t!("sound.headphones"),
                )
                .sized(px(40.), px(20.))
                .on_click(cx.listener(|view, _, window, cx| view.show(Form::Search(Vec::new(), None), window, cx))),
            )
            .into_any_element()
    }

    pub(super) fn input_changed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if !matches!(self.form, Some(Form::Search(..))) {
            return;
        }
        self.search = None;
        let text = self.input.read(cx).value().trim().to_owned();
        self.form = Some(Form::Search(Vec::new(), None));
        if text.is_empty() {
            return;
        }
        let request = self.ui.engine.query(Query::Headphones {
            text: text.clone(),
            limit: 8,
        });
        self.search = Some(cx.spawn(async move |view, cx| {
            let answer = request.await;
            let _ = view.update(cx, |view, cx| {
                if !matches!(view.form, Some(Form::Search(..))) || view.input.read(cx).value().trim() != text {
                    return;
                }
                view.form = Some(match answer {
                    Ok(QueryResult::Headphones(hits)) => {
                        let empty = hits.is_empty().then(|| t!("sound.no-match"));
                        Form::Search(hits, empty)
                    }
                    _ => Form::Search(Vec::new(), Some(t!("sound.search-failed"))),
                });
                cx.notify();
            });
        }));
    }

    pub(super) fn submit(&mut self, cx: &mut Context<Self>) {
        let intent = match &self.form {
            Some(Form::Save) => {
                let name = self.input.read(cx).value().trim().to_owned();
                if name.is_empty() {
                    return;
                }
                SoundIntent::SaveEq {
                    id: None,
                    name,
                    curve: self.curve.clone(),
                }
            }
            Some(Form::Search(hits, _)) if !hits.is_empty() => SoundIntent::UseHeadphones {
                key: hits[0].key.clone(),
            },
            _ => return,
        };
        self.dispatch(intent, cx);
    }

    pub(super) fn form_view(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let form = self.form.as_ref()?;
        let (id, label) = match form {
            Form::Save => ("sound-name", t!("sound.name")),
            Form::Search(..) => ("sound-search", t!("sound.headphones")),
        };
        let mut bar = h_flex().w_full().gap_2().child(
            div()
                .flex_1()
                .min_w_0()
                .child(field(&self.input, label.clone()).id(id).w_full()),
        );
        if matches!(form, Form::Save) {
            bar = bar.child(
                button("sound-save-as", t!("sound.save-as"))
                    .primary()
                    .disabled(self.input.read(cx).value().trim().is_empty())
                    .on_click(cx.listener(|view, _, _, cx| view.submit(cx))),
            );
        }
        bar = bar.child(
            button("sound-cancel", t!("sound.cancel"))
                .ghost()
                .on_click(cx.listener(|view, _, _, cx| view.close_form(cx))),
        );
        let mut body = v_flex().gap_2().w_full().child(label).child(bar);
        if let Form::Search(hits, status) = form {
            body = body.children(status.clone());
            for (i, hit) in hits.iter().enumerate() {
                let key = hit.key.clone();
                let name = if hit.measured_by.is_empty() {
                    SharedString::from(hit.name.clone())
                } else {
                    t!("sound.measured", name = hit.name.clone(), by = hit.measured_by.clone())
                };
                body = body.child(button(("sound-hit", i), name).ghost().on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.dispatch(SoundIntent::UseHeadphones { key: key.clone() }, cx);
                    },
                )));
            }
        }
        Some(body.into_any_element())
    }
}
