//! Segmented choices for settings with a few named values.

use std::sync::Arc;

use au_contracts::engine::{CloseAction, EngineApi, Intent, Quality, SettingKey, SettingsIntent};
use au_contracts::theme::ThemeMode;
use au_ui_kit::controls::Sizable as _;
use au_ui_kit::t;
use gpui_kit::base::A11yDisabledExt as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
};
use serde_json::Value;

use super::format::{close_label, mode_label, parse, quality_label};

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
        .children(
            labels
                .into_iter()
                .map(|text| Tab::new().label(text).disabled(disabled)),
        );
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
