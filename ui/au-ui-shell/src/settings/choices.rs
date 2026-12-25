//! Segmented choices for settings with a few named values.

use std::sync::Arc;

use au_contracts::engine::{CloseAction, EngineApi, Intent, Quality, SettingKey, SettingsIntent};
use au_contracts::home::Accent;
use au_contracts::theme::{Rgba, ThemeMode};
use au_ui_kit::controls::{Disableable as _, Sizable as _, field};
use au_ui_kit::t;
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, px,
};
use serde_json::Value;

use super::format::{close_label, mode_label, parse, quality_label, seek_label};

/// What an own colour begins with: the gold of the app.
const OWN_COLOUR: Rgba = Rgba(0xE9B4_4CFF);

pub(super) fn quality(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    label: &SharedString,
    blocked: bool,
) -> AnyElement {
    let key = key.clone();
    const CHOICES: [Quality; 6] = [
        Quality::Original,
        Quality::Kbps320,
        Quality::Kbps256,
        Quality::Kbps192,
        Quality::Kbps128,
        Quality::Kbps96,
    ];
    let selected = parse::<Quality>(current).unwrap_or_default();
    let chosen = CHOICES.iter().position(|quality| *quality == selected).unwrap_or(0);
    let labels = CHOICES.iter().copied().map(quality_label).collect();
    choices_control(
        format!("choices-{key}"),
        label.clone(),
        labels,
        chosen,
        blocked,
        move |index, _, _| {
            let quality = CHOICES.get(index).copied().unwrap_or_default();
            if let Ok(value) = serde_json::to_value(quality) {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: key.clone(),
                    value,
                }));
            }
        },
    )
}

pub(super) fn seek_step(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    label: &SharedString,
    blocked: bool,
) -> AnyElement {
    const CHOICES: [u8; 3] = [5, 10, 30];
    let key = key.clone();
    let selected = parse::<u8>(current).unwrap_or(5);
    let chosen = CHOICES.iter().position(|step| *step == selected).unwrap_or(0);
    let labels = CHOICES.into_iter().map(seek_label).collect();
    choices_control(
        format!("choices-{key}"),
        label.clone(),
        labels,
        chosen,
        blocked,
        move |index, _, _| {
            if let Some(&seconds) = CHOICES.get(index) {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: key.clone(),
                    value: Value::from(seconds),
                }));
            }
        },
    )
}

pub(super) fn close(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    label: &SharedString,
    blocked: bool,
) -> AnyElement {
    let key = key.clone();
    const CHOICES: [CloseAction; 3] = [CloseAction::Ask, CloseAction::Tray, CloseAction::Quit];
    let selected = parse::<CloseAction>(current).unwrap_or_default();
    let chosen = CHOICES.iter().position(|action| *action == selected).unwrap_or(0);
    let labels = CHOICES.iter().copied().map(close_label).collect();
    choices_control(
        format!("choices-{key}"),
        label.clone(),
        labels,
        chosen,
        blocked,
        move |index, _, _| {
            let action = CHOICES.get(index).copied().unwrap_or_default();
            if let Ok(value) = serde_json::to_value(action) {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: key.clone(),
                    value,
                }));
            }
        },
    )
}

pub(super) fn mode(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    label: &SharedString,
    blocked: bool,
) -> AnyElement {
    let key = key.clone();
    const CHOICES: [ThemeMode; 4] = [ThemeMode::System, ThemeMode::Light, ThemeMode::Dark, ThemeMode::Amoled];
    let selected = parse::<ThemeMode>(current).unwrap_or_default();
    let chosen = CHOICES.iter().position(|mode| *mode == selected).unwrap_or(0);
    let labels = CHOICES.iter().copied().map(mode_label).collect();
    choices_control(
        format!("choices-{key}"),
        label.clone(),
        labels,
        chosen,
        blocked,
        move |index, _, _| {
            let mode = CHOICES.get(index).copied().unwrap_or_default();
            if let Ok(value) = serde_json::to_value(mode) {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: key.clone(),
                    value,
                }));
            }
        },
    )
}

/// Where the colours come from. The field for a colour is only there for an own one.
pub(super) fn accent(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    input: &Entity<InputState>,
    label: &SharedString,
    blocked: bool,
) -> AnyElement {
    let key = key.clone();
    let now = parse::<Accent>(current).unwrap_or_default();
    let own = matches!(now, Accent::Fixed { .. });
    let chosen = match now {
        Accent::Neutral => 1,
        Accent::Fixed { .. } => 2,
        _ => 0,
    };
    let labels = vec![
        t!("settings.accent-auto"),
        t!("settings.accent-neutral"),
        t!("settings.accent-own"),
    ];
    let choices = choices_control(
        format!("choices-{key}"),
        label.clone(),
        labels,
        chosen,
        blocked,
        move |index, _, _| {
            let accent = match index {
                0 => Accent::Auto,
                1 => Accent::Neutral,
                _ if own => return,
                _ => Accent::Fixed { color: OWN_COLOUR },
            };
            if let Ok(value) = serde_json::to_value(accent) {
                engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: key.clone(),
                    value,
                }));
            }
        },
    );
    let mut row = div().flex().items_center().gap_2().child(choices);
    if own {
        row = row.child(
            field(input, t!("settings.accent-field"))
                .id("input-theme.accent")
                .w(px(110.0))
                .disabled(blocked),
        );
    }
    row.into_any_element()
}

pub(super) fn motion(
    key: &SettingKey,
    engine: Arc<dyn EngineApi>,
    current: &Value,
    label: &SharedString,
    blocked: bool,
) -> AnyElement {
    let key = key.clone();
    let chosen = if current.is_null() {
        0
    } else if current.as_bool() == Some(true) {
        1
    } else {
        2
    };
    let labels = vec![
        t!("settings.motion-system"),
        t!("settings.motion-on"),
        t!("settings.motion-off"),
    ];
    choices_control(
        format!("choices-{key}"),
        label.clone(),
        labels,
        chosen,
        blocked,
        move |index, _, _| {
            let value = match index {
                0 => Value::Null,
                1 => Value::Bool(true),
                _ => Value::Bool(false),
            };
            engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: key.clone(),
                value,
            }));
        },
    )
}

fn choices_control(
    id: String,
    label: SharedString,
    labels: Vec<SharedString>,
    chosen: usize,
    disabled: bool,
    on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let bar = TabBar::new(format!("bar-{id}"))
        .segmented()
        .small()
        .selected_index(chosen)
        .on_click(move |index: &usize, window: &mut Window, cx: &mut App| {
            on_choose(*index, window, cx);
        })
        .children(labels.into_iter().map(|text| Tab::new().label(text).disabled(disabled)));
    div()
        .id(id)
        .flex()
        .role(Role::Group)
        .aria_label(label)
        .child(bar)
        .test_support()
        .a11y_disabled(disabled)
        .into_any_element()
}
