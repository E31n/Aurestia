//! The root size is independent of both the chosen typeface and the window's pixel scale.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::nav::Route;
use au_ui_kit::controls::{SliderEvent, SliderState, slider};
use au_ui_kit::{ROOT_FONT_SIZE, Tokens, UiCx, follow_when, t};
use gpui_kit::component::Theme;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Entity, Global, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, TestSupportExt as _, Window, div, px,
};

const SETTING: &str = "font.size";
const MIN: u8 = 8;
const MAX: u8 = 24;

pub(in crate::settings) fn key() -> SettingKey {
    SettingKey::Ui(SETTING.into())
}

fn saved(settings: &SettingsSlice) -> u8 {
    settings.ui::<u8>(SETTING).unwrap_or(ROOT_FONT_SIZE).clamp(MIN, MAX)
}

struct RootSize(u8);
impl Global for RootSize {}

fn sync_theme(cx: &mut App) {
    let size = px(f32::from(cx.global::<RootSize>().0));
    if Theme::global(cx).font_size != size {
        Theme::update(cx, |theme| theme.font_size = size);
    }
}

fn apply(size: u8, cx: &mut App) {
    cx.set_global(RootSize(size));
    sync_theme(cx);
}

pub(super) fn watch<V: 'static>(ui: &UiCx, cx: &mut Context<V>) {
    let settings = &ui.engine.slices().settings;
    apply(saved(&settings.borrow()), cx);
    follow_when(
        settings,
        cx,
        |a, b| saved(a) != saved(b),
        |_, next, cx| apply(saved(&next), cx),
    );
    // A palette transition or family change reinstalls the entire GPUI theme, including its base size.
    cx.observe_global::<Theme>(|_, cx| sync_theme(cx)).detach();
}

struct Picker {
    ui: UiCx,
    seen: u8,
    state: Entity<SliderState>,
    _change: Subscription,
}

pub(in crate::settings) fn picker(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        let seen = saved(&ui.engine.slices().settings.borrow());
        let state = cx.new(|_| {
            SliderState::new()
                .min(f32::from(MIN))
                .max(f32::from(MAX))
                .step(1.)
                .default_value(f32::from(seen))
        });
        let change = cx.subscribe(&state, |picker: &mut Picker, _, event: &SliderEvent, cx| {
            match event {
                SliderEvent::Change(value) => apply(value.end().round() as u8, cx),
                SliderEvent::Release(value) => {
                    let size = value.end().round() as u8;
                    let intent = if size == ROOT_FONT_SIZE {
                        SettingsIntent::Reset { key: key() }
                    } else {
                        SettingsIntent::Set {
                            key: key(),
                            value: size.into(),
                        }
                    };
                    picker.ui.engine.dispatch(Intent::Settings(intent));
                }
            }
            cx.notify();
        });
        follow_when(
            &ui.engine.slices().settings,
            cx,
            |a, b| saved(a) != saved(b),
            |_, _, _| {},
        );
        Picker {
            ui,
            seen,
            state,
            _change: change,
        }
    })
    .into()
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = saved(&self.ui.engine.slices().settings.borrow());
        if self.seen != current {
            self.seen = current;
            self.state
                .update(cx, |state, cx| state.set_value(f32::from(current), window, cx));
        }
        let size = self.state.read(cx).value().end().round().to_string();
        div()
            .id("control-ui.font.size")
            .test_support()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_w_0()
            .w(px(super::FIELD_WIDTH))
            .max_w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(slider(&self.state, t!("settings.appearance.font-size-label")).comfortable()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(68.))
                    .text_right()
                    .whitespace_nowrap()
                    .text_color(Tokens::get(cx).ink_muted)
                    .child(t!("settings.appearance.font-size-value", size = size)),
            )
    }
}
