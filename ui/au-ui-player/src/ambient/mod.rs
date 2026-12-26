//! Ambient sounds: rain and seven others, each with its own level, with the music or without it.

use au_contracts::audio::AmbientLayer;
use au_contracts::engine::{Intent, PlaybackIntent};
use au_contracts::nav::RouteKind;
use au_dsp::ambient::SOUNDS;
use au_ui_kit::controls::{ButtonVariants as _, SliderEvent, SliderState, button, icon, slider, slider_state};
use au_ui_kit::{Registry, Tokens, UiCx, follow_when, t};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window, div, px, text,
};

/// How loud a sound begins. The music stays in front.
const FIRST: f32 = 0.5;

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Ambient, |_, ui, _, cx| Ambient::new(ui, cx).into());
}

struct Ambient {
    ui: UiCx,
    /// One for each of [`SOUNDS`].
    levels: Vec<Entity<SliderState>>,
    _subs: Vec<Subscription>,
}

fn look(sound: &str) -> &'static str {
    match sound {
        "rain" => "cloud-rain",
        "vinyl" => "vinyl",
        "cafe" => "cup-hot",
        "fire" => "bonfire",
        "wind" => "wind",
        "train" => "tram",
        "waves" => "water",
        _ => "soundwave",
    }
}

impl Ambient {
    fn new(ui: UiCx, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            follow_when(
                &ui.engine.slices().playback,
                cx,
                |old, new| old.ambient != new.ambient,
                |_: &mut Self, _, _| {},
            );
            let levels: Vec<_> = SOUNDS.iter().map(|_| slider_state(0.0, 1.0, FIRST, cx)).collect();
            let subs = levels
                .iter()
                .zip(SOUNDS)
                .map(|(state, sound)| {
                    cx.subscribe(state, move |view: &mut Self, _, event: &SliderEvent, _| {
                        if let SliderEvent::Change(value) = event {
                            view.set(sound, Some(value.end().clamp(0.0, 1.0)));
                        }
                    })
                })
                .collect();
            Self {
                ui,
                levels,
                _subs: subs,
            }
        })
    }

    fn layers(&self) -> Vec<AmbientLayer> {
        self.ui.engine.slices().playback.borrow().ambient.clone()
    }

    fn send(&self, layers: Vec<AmbientLayer>) {
        self.ui
            .engine
            .dispatch(Intent::Playback(PlaybackIntent::SetAmbient { layers }));
    }

    /// `None` turns it off.
    fn set(&self, sound: &str, volume: Option<f32>) {
        let mut layers = self.layers();
        let known = layers.iter_mut().find(|layer| layer.sound == sound);
        match (known, volume) {
            (Some(layer), Some(volume)) => layer.volume = volume,
            (None, Some(volume)) => layers.push(AmbientLayer {
                sound: sound.to_owned(),
                volume,
            }),
            (_, None) => layers.retain(|layer| layer.sound != sound),
        }
        self.send(layers);
    }

    fn toggle(&self, at: usize, cx: &App) {
        let sound = SOUNDS[at];
        let on = self.layers().iter().any(|layer| layer.sound == sound);
        let level = self.levels[at].read(cx).value().end();
        self.set(sound, (!on).then_some(if level > 0.0 { level } else { FIRST }));
    }

    fn tile(&self, at: usize, level: Option<f32>, tokens: &Tokens, cx: &mut Context<Self>) -> AnyElement {
        let sound = SOUNDS[at];
        let name: SharedString = t!(&format!("ambient.{sound}"));
        let ink = if level.is_some() { tokens.ink } else { tokens.ink_muted };
        let spoken = t!(
            "ambient.level",
            sound = name.as_ref(),
            level = format!("{:.0}", level.unwrap_or(0.0) * 100.0)
        );
        let hover = tokens.hover;
        let focus = tokens.focus;
        let head = div()
            .id(format!("ambient-{sound}"))
            .test_support()
            .role(Role::Switch)
            .aria_label(name.clone())
            .aria_toggled(level.is_some().into())
            .tab_stop(true)
            .flex()
            .items_center()
            .gap(px(14.0))
            .h(px(52.0))
            .px(px(16.0))
            .rounded(px(14.0))
            .cursor_pointer()
            .text_color(ink)
            .hover(move |style| style.bg(hover))
            .active(|style| style.bg(tokens.press))
            .border_2()
            .border_color(focus.opacity(0.0))
            .focus_visible(move |style| style.border_color(focus))
            .on_click(cx.listener(move |view, _, _, cx| view.toggle(at, cx)))
            .on_key_down(cx.listener(move |view, event: &KeyDownEvent, window, cx| {
                if !event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    view.toggle(at, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(icon(look(sound)).size(px(22.0)).text_color(if level.is_some() {
                tokens.accent
            } else {
                tokens.ink_muted
            }))
            .child(div().flex_1().text_size(px(15.0)).child(text!(name)));
        div()
            .w(px(196.0))
            .flex_grow(1.0)
            .rounded(px(14.0))
            .bg(tokens.pressable(if level.is_some() { 0.09 } else { 0.04 }))
            .child(head)
            .child(
                // Always there, so nothing jumps when a sound is turned on.
                div()
                    .px(px(18.0))
                    .pb(px(14.0))
                    .opacity(if level.is_some() { 1.0 } else { 0.35 })
                    .child(slider(&self.levels[at], spoken)),
            )
            .into_any_element()
    }
}

impl Render for Ambient {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let layers = self.layers();
        let mut tiles = div().flex().flex_wrap().gap(px(12.0));
        for (at, sound) in SOUNDS.iter().enumerate() {
            let level = layers
                .iter()
                .find(|layer| layer.sound == *sound)
                .map(|layer| layer.volume);
            if let Some(level) = level
                && (self.levels[at].read(cx).value().end() - level).abs() > 1e-3
            {
                self.levels[at].update(cx, |state, cx| state.set_value(level, window, cx));
            }
            tiles = tiles.child(self.tile(at, level, &tokens, cx));
        }
        let mut foot = div()
            .flex()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(8.0))
            .min_h(px(36.0))
            .text_size(px(13.0))
            .text_color(tokens.ink_muted)
            .child(text!(t!("ambient.help")));
        if !layers.is_empty() {
            foot = foot.child(
                button("ambient-off", t!("ambient.off"))
                    .ghost()
                    .on_click(cx.listener(|view, _, _, _| view.send(Vec::new()))),
            );
        }
        div()
            .id("ambient-page")
            .size_full()
            .overflow_y_scroll()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .p(px(24.0))
            .child(
                div()
                    .max_w(px(860.0))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .child(tiles)
                    .child(foot),
            )
    }
}
