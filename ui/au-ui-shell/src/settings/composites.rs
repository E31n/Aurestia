//! Controls that combine several parts: lyrics layers, translation and shuffle rules.

use std::sync::Arc;

use au_contracts::engine::{EngineApi, Intent, SettingKey, SettingsIntent, ShuffleRules, TranslateService};
use au_contracts::lyrics::LyricLayers;
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, Selectable as _, Sizable as _, SliderEvent, SliderState, button, field,
    slider, switch,
};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::input::InputState;
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Subscription, TestSupportExt as _, div, px, text,
};
use serde_json::Value;

use super::format::{effective, parse};

const DEFAULT_LIBRE_URL: &str = "http://localhost:5000";

pub(super) struct ShuffleState {
    pub(super) artist: Entity<SliderState>,
    pub(super) album: Entity<SliderState>,
    pub(super) recency: Entity<SliderState>,
    pub(super) under: Entity<SliderState>,
    pub(super) rating: Entity<SliderState>,
}

#[derive(Clone, Copy)]
enum ShuffleField {
    Artist,
    Album,
    Recency,
    Under,
    Rating,
}

pub(super) fn make_shuffle<V: 'static>(
    key: &SettingKey,
    rules: &ShuffleRules,
    engine: Arc<dyn EngineApi>,
    cx: &mut Context<V>,
) -> (ShuffleState, Vec<Subscription>) {
    let artist = cx.new(|_| {
        SliderState::new()
            .min(0.0)
            .max(20.0)
            .step(1.0)
            .default_value(f32::from(rules.artist_gap))
    });
    let album = cx.new(|_| {
        SliderState::new()
            .min(0.0)
            .max(10.0)
            .step(1.0)
            .default_value(f32::from(rules.album_gap))
    });
    let recency = cx.new(|_| {
        SliderState::new()
            .min(0.0)
            .max(100.0)
            .step(5.0)
            .default_value(rules.recency_weight * 100.0)
    });
    let under = cx.new(|_| {
        SliderState::new()
            .min(0.0)
            .max(120.0)
            .step(5.0)
            .default_value(f32::from(rules.skip_under_s))
    });
    let rating = cx.new(|_| {
        SliderState::new()
            .min(0.0)
            .max(5.0)
            .step(1.0)
            .default_value(f32::from(rules.skip_rating_at_most))
    });
    let subs = vec![
        subscribe_shuffle(cx, &artist, key.clone(), ShuffleField::Artist, engine.clone()),
        subscribe_shuffle(cx, &album, key.clone(), ShuffleField::Album, engine.clone()),
        subscribe_shuffle(cx, &recency, key.clone(), ShuffleField::Recency, engine.clone()),
        subscribe_shuffle(cx, &under, key.clone(), ShuffleField::Under, engine.clone()),
        subscribe_shuffle(cx, &rating, key.clone(), ShuffleField::Rating, engine),
    ];
    (
        ShuffleState {
            artist,
            album,
            recency,
            under,
            rating,
        },
        subs,
    )
}

pub(super) fn shuffle(
    shuffle: &ShuffleState,
    compact: bool,
    cx: &gpui_kit::App,
    blocked: bool,
    tokens: &Tokens,
) -> AnyElement {
    let value = |slider: &Entity<SliderState>| slider.read(cx).value().end().round() as u32;
    let recency = value(&shuffle.recency);
    let rating = if value(&shuffle.rating) == 0 {
        t!("settings.off")
    } else {
        t!("settings.rating-value", value = value(&shuffle.rating).to_string())
    };
    let line =
        |index: usize, label_key: &'static str, state: &Entity<SliderState>, value: SharedString| -> AnyElement {
            let label = t!(label_key);
            let name = div()
                .min_w_0()
                .text_size(px(14.))
                .text_color(tokens.ink)
                .child(text!(id = ("shuffle-label", index), label.clone()));
            let value = div()
                .id(("shuffle-readout", index))
                .test_support()
                .min_w(px(64.))
                .flex_shrink_0()
                .text_right()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_size(px(14.))
                .text_color(tokens.ink_muted)
                .child(text!(id = ("shuffle-value", index), value));
            let track = div()
                .id(("shuffle-track", index))
                .test_support()
                .min_w_0()
                .child(slider(state, label).comfortable().disabled(blocked));
            let row = div().flex().w_full().flex_shrink_0();
            if compact {
                row.flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(name)
                            .child(value),
                    )
                    .child(track.w_full())
            } else {
                row.items_center()
                    .gap_4()
                    .child(name.w(px(184.)))
                    .child(track.flex_1())
                    .child(value)
            }
            .into_any_element()
        };
    let mut block = div().flex().flex_col().gap(px(16.)).w_full().py_2();
    block = block
        .child(line(
            0,
            "settings.shuffle-artist-label",
            &shuffle.artist,
            SharedString::from(value(&shuffle.artist).to_string()),
        ))
        .child(line(
            1,
            "settings.shuffle-album-label",
            &shuffle.album,
            SharedString::from(value(&shuffle.album).to_string()),
        ))
        .child(line(
            2,
            "settings.shuffle-recency-label",
            &shuffle.recency,
            t!("settings.percent", value = recency.to_string()),
        ))
        .child(line(
            3,
            "settings.shuffle-under-label",
            &shuffle.under,
            t!("settings.seconds", value = value(&shuffle.under).to_string()),
        ))
        .child(line(4, "settings.shuffle-rating-label", &shuffle.rating, rating));
    block.into_any_element()
}

pub(super) fn layers(key: &SettingKey, engine: Arc<dyn EngineApi>, current: &Value, blocked: bool) -> AnyElement {
    let layers = parse::<LyricLayers>(current).unwrap_or_default();
    div()
        .flex()
        .flex_col()
        .gap_4()
        .child(layer_switch(
            format!("switch-{key}-reading"),
            t!("settings.layers-reading"),
            layers.reading,
            blocked,
            key.clone(),
            LayerField::Reading,
            engine.clone(),
        ))
        .child(layer_switch(
            format!("switch-{key}-romanized"),
            t!("settings.layers-romanized"),
            layers.romanized,
            blocked,
            key.clone(),
            LayerField::Romanized,
            engine.clone(),
        ))
        .child(layer_switch(
            format!("switch-{key}-translation"),
            t!("settings.layers-translation"),
            layers.translation,
            blocked,
            key.clone(),
            LayerField::Translation,
            engine,
        ))
        .into_any_element()
}

pub(super) fn translate(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    url: &Entity<InputState>,
    blocked: bool,
) -> AnyElement {
    let key = key.clone();
    let service = parse::<TranslateService>(current).unwrap_or_default();
    let libre = matches!(service, TranslateService::LibreTranslate { .. });
    let my = {
        let engine = engine.clone();
        let key = key.clone();
        button(format!("choice-{key}-my-memory"), t!("settings.translate-mymemory"))
            .ghost()
            .selected(!libre)
            .aria_selected(!libre)
            .disabled(blocked)
            .on_click(move |_, _, _| {
                if let Ok(value) = serde_json::to_value(TranslateService::MyMemory) {
                    engine.dispatch(Intent::Settings(SettingsIntent::Set {
                        key: key.clone(),
                        value,
                    }));
                }
            })
    };
    let libre_button = {
        let url = url.clone();
        let engine = engine.clone();
        let key = key.clone();
        button(
            format!("choice-{key}-libre-translate"),
            t!("settings.translate-libretranslate"),
        )
        .ghost()
        .selected(libre)
        .aria_selected(libre)
        .disabled(blocked)
        .on_click(move |_, _, cx| {
            let text = url.read(cx).value().trim().to_owned();
            let target = if text.is_empty() {
                DEFAULT_LIBRE_URL.to_owned()
            } else {
                text
            };
            let service = TranslateService::LibreTranslate { url: target };
            if let Ok(value) = serde_json::to_value(service)
                && key.check(&value).is_ok()
            {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: key.clone(),
                    value,
                }));
            }
        })
    };
    let mut row = div()
        .min_w_0()
        .max_w_full()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(my)
        .child(libre_button);
    if libre {
        row = row.child(
            field(url, t!("settings.translate-url-label"))
                .id(format!("input-{key}"))
                .w(px(280.))
                .large()
                .max_w_full()
                .disabled(blocked),
        );
    }
    row.into_any_element()
}

fn subscribe_shuffle<V: 'static>(
    cx: &mut Context<V>,
    slider_state: &Entity<SliderState>,
    key: SettingKey,
    field: ShuffleField,
    engine: Arc<dyn EngineApi>,
) -> Subscription {
    cx.subscribe(
        slider_state,
        move |_: &mut V, _: Entity<SliderState>, event: &SliderEvent, cx: &mut Context<V>| {
            cx.notify();
            if let SliderEvent::Release(value) = event {
                let slice = engine.slices().settings.borrow().clone();
                let mut rules = parse::<ShuffleRules>(&effective(&key, slice.as_ref())).unwrap_or_default();
                let value = value.end();
                match field {
                    ShuffleField::Artist => rules.artist_gap = value.round().clamp(0.0, 20.0) as u8,
                    ShuffleField::Album => rules.album_gap = value.round().clamp(0.0, 10.0) as u8,
                    ShuffleField::Recency => rules.recency_weight = (value / 100.0).clamp(0.0, 1.0),
                    ShuffleField::Under => rules.skip_under_s = value.round().clamp(0.0, 120.0) as u16,
                    ShuffleField::Rating => rules.skip_rating_at_most = value.round().clamp(0.0, 5.0) as u8,
                }
                if let Ok(value) = serde_json::to_value(rules)
                    && key.check(&value).is_ok()
                {
                    engine.dispatch(Intent::Settings(SettingsIntent::Set {
                        key: key.clone(),
                        value,
                    }));
                }
            }
        },
    )
}

#[derive(Clone, Copy)]
enum LayerField {
    Reading,
    Romanized,
    Translation,
}

fn layer_switch(
    id: String,
    label: SharedString,
    on: bool,
    blocked: bool,
    key: SettingKey,
    field: LayerField,
    engine: Arc<dyn EngineApi>,
) -> Switch {
    switch(id, label, on)
        .disabled(blocked)
        .on_change(move |next: &bool, _, _| {
            let key = key.clone();
            let slice = engine.slices().settings.borrow().clone();
            let mut layers = parse::<LyricLayers>(&effective(&key, slice.as_ref())).unwrap_or_default();
            match field {
                LayerField::Reading => layers.reading = *next,
                LayerField::Romanized => layers.romanized = *next,
                LayerField::Translation => layers.translation = *next,
            }
            if let Ok(value) = serde_json::to_value(layers)
                && key.check(&value).is_ok()
            {
                engine.dispatch(Intent::Settings(SettingsIntent::Set { key, value }));
            }
        })
}
