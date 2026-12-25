//! A mix belongs to the player, even with an empty queue.

use std::time::Duration;

use au_contracts::audio::AmbientLayer;
use au_contracts::engine::{Intent, PlaybackIntent};
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, Sizable as _, SliderEvent, SliderState, button, slider, slider_state,
};
use au_ui_kit::{Command, IconName, Registry, Tokens, UiCx, follow, t};
use gpui_kit::component::{Icon, h_flex, switch::Switch, v_flex};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Task, TestSupportExt as _,
    Window, div, px, text,
};

const SOUNDS: [(&str, &str, IconName); 8] = [
    ("rain", "practice.rain", IconName::CloudRain),
    ("brown-noise", "practice.brown-noise", IconName::NoiseSquare),
    ("vinyl", "practice.vinyl", IconName::Vinyl),
    ("cafe", "practice.cafe", IconName::CupHot),
    ("fire", "practice.fire", IconName::Fire),
    ("wind", "practice.wind", IconName::Wind),
    ("train", "practice.train", IconName::Tram),
    ("waves", "practice.waves", IconName::Water),
];

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Ambient, open);
    reg.command(Command {
        id: "ambient-sounds",
        title: "practice.ambient",
        section: "player",
        keys: &[],
        widgets: None,
        run: |ui, cx| {
            ui.nav.go(
                Route {
                    kind: RouteKind::Ambient,
                    id: None,
                    text: None,
                },
                cx,
            )
        },
    });
}

struct Ambient {
    ui: UiCx,
    previous: Vec<AmbientLayer>,
    channels: Vec<Channel>,
    pending: bool,
    tick: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

struct Channel {
    on: bool,
    level: f32,
    slider: Entity<SliderState>,
}

fn open(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    let previous = ui.engine.slices().playback.borrow().ambient.clone();
    cx.new(|cx: &mut Context<Ambient>| {
        let mut subscriptions = vec![cx.on_release(|view, _| {
            if view.pending {
                view.send();
            }
        })];
        let mut channels = Vec::new();
        for (index, (sound, _, _)) in SOUNDS.into_iter().enumerate() {
            let layer = previous.iter().find(|layer| layer.sound == sound);
            let level = layer.map_or(0.4, |layer| layer.volume);
            let slider = slider_state(0.0, 1.0, level, cx);
            subscriptions.push(cx.subscribe(&slider, move |view, _, event: &SliderEvent, cx| {
                let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                let level = (value.end() * 100.0).round() / 100.0;
                let channel = &mut view.channels[index];
                if channel.on && channel.level != level {
                    channel.level = level;
                    view.pending = true;
                    if view.tick.is_none() {
                        view.pump(cx);
                    }
                    cx.notify();
                }
            }));
            channels.push(Channel {
                on: layer.is_some(),
                level,
                slider,
            });
        }
        follow(&ui.engine.slices().playback, cx, |view, play, _| {
            if view.previous == play.ambient {
                return;
            }
            view.previous.clone_from(&play.ambient);
            if !view.pending {
                for ((sound, _, _), channel) in SOUNDS.into_iter().zip(&mut view.channels) {
                    let layer = play.ambient.iter().find(|layer| layer.sound == sound);
                    channel.on = layer.is_some();
                    if let Some(layer) = layer {
                        channel.level = layer.volume;
                    }
                }
            }
        });
        Ambient {
            ui,
            previous,
            channels,
            pending: false,
            tick: None,
            _subscriptions: subscriptions,
        }
    })
    .into()
}

impl Ambient {
    fn send(&mut self) {
        self.pending = false;
        let layers = SOUNDS
            .into_iter()
            .zip(&self.channels)
            .filter(|(_, c)| c.on)
            .map(|((sound, _, _), c)| AmbientLayer {
                sound: sound.into(),
                volume: c.level,
            })
            .collect();
        self.ui
            .engine
            .dispatch(Intent::Playback(PlaybackIntent::SetAmbient { layers }));
    }

    // Coalesce the whole mix, including the final movement of a short drag.
    fn pump(&mut self, cx: &mut Context<Self>) {
        self.send();
        self.tick = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(34)).await;
            let _ = view.update(cx, |view, cx| {
                view.tick = None;
                if view.pending {
                    view.pump(cx);
                }
            });
        }));
    }
}

impl Render for Ambient {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let playing = SOUNDS
            .into_iter()
            .zip(&self.channels)
            .filter(|(_, c)| c.on)
            .map(|((_, key, _), _)| t!(key).to_string())
            .collect::<Vec<_>>();
        let summary = if playing.is_empty() {
            t!("practice.quiet")
        } else {
            t!("practice.playing", names = playing.join(", "))
        };
        let header = h_flex()
            .w_full()
            .gap_3()
            .min_h(px(48.0))
            .pb_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(tokens.ink_muted)
                    .child(text!(summary)),
            )
            .child(
                button("ambient-off", t!("practice.all-off"))
                    .ghost()
                    .small()
                    .disabled(playing.is_empty())
                    .on_click(cx.listener(|view, _, _, cx| {
                        for c in &mut view.channels {
                            c.on = false;
                        }
                        view.send();
                        cx.notify();
                    })),
            );
        let mut page = v_flex()
            .w_full()
            .max_w(px(860.0))
            .py_4()
            .flex_shrink_0()
            .child(
                div()
                    .text_size(px(22.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("practice.ambient")),
            )
            .child(header);
        let narrow = window.viewport_size().width < px(580.0);
        for (index, ((_, key, icon), c)) in SOUNDS.into_iter().zip(&self.channels).enumerate() {
            let name = t!(key);
            let toggle = Switch::new(("ambient-switch", index))
                .accessibility_label(name.clone())
                .checked(c.on)
                .on_change(cx.listener(move |view, on: &bool, _, cx| {
                    view.channels[index].on = *on;
                    view.send();
                    cx.notify();
                }));
            let mut row = h_flex()
                .w_full()
                .gap_3()
                .min_h(px(48.0))
                .child(Icon::new(icon).text_color(if c.on { tokens.accent } else { tokens.ink_muted }))
                .child(div().min_w(px(104.0)).flex_1().child(name.clone()));
            let mut section = v_flex().w_full().border_t_1().border_color(tokens.border);
            if c.on {
                if (c.slider.read(cx).value().end() - c.level).abs() > 1e-4 {
                    c.slider.update(cx, |state, cx| state.set_value(c.level, window, cx));
                }
                let value = t!("practice.percent", value = format!("{:.0}", c.level * 100.0));
                let volume = h_flex()
                    .w_full()
                    .max_w(px(460.0))
                    .min_w_0()
                    .gap_2()
                    .child(
                        div()
                            .id(("ambient-volume", index))
                            .test_support()
                            .flex_1()
                            .min_w_0()
                            .child(slider(&c.slider, t!("practice.level", name = &*name, value = &*value))),
                    )
                    .child(div().w(px(44.0)).text_right().text_color(tokens.ink_muted).child(value));
                if narrow {
                    section = section
                        .child(row.child(toggle))
                        .child(div().pl_8().pb_3().child(volume));
                    page = page.child(section);
                    continue;
                }
                row = row.child(div().w(px(460.0)).min_w_0().child(volume));
            }
            page = page.child(section.child(row.child(toggle)));
        }
        v_flex()
            .id("ambient-page")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .items_center()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .text_size(px(14.0))
            .px_4()
            .child(page)
    }
}
