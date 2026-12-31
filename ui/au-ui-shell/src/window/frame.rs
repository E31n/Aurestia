//! What the user changes about the frame itself: how wide the rail is and how large everything is drawn.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_ui_kit::{Command, Registry, UiCx};
use gpui_kit::{App, Global};
use serde_json::json;

const SIDEBAR_EXPANDED: &str = "sidebar.expanded";

// Keep toggles immediate even while the engine is persisting the change.
pub(super) struct Wide(pub bool);
impl Global for Wide {}

const STEPS: [f32; 11] = [0.5, 0.67, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5];

/// How large the user wants everything, 1 is as the system says.
pub fn zoom(ui: &UiCx) -> f32 {
    let saved = ui.engine.slices().settings.borrow().ui::<f32>("zoom");
    saved
        .filter(|zoom| zoom.is_finite())
        .map_or(1.0, |zoom| zoom.clamp(STEPS[0], STEPS[STEPS.len() - 1]))
}

fn set(ui: &UiCx, zoom: f32) {
    let key = SettingKey::Ui("zoom".into());
    ui.engine.dispatch(Intent::Settings(if zoom == 1.0 {
        SettingsIntent::Reset { key }
    } else {
        SettingsIntent::Set {
            key,
            value: json!(zoom),
        }
    }));
}

/// Narrow windows temporarily hide labels without changing the saved preference.
pub(super) fn saved_expansion(settings: &SettingsSlice) -> bool {
    settings.ui::<bool>(SIDEBAR_EXPANDED).unwrap_or(false)
}

pub(super) fn wide(cx: &App) -> bool {
    cx.try_global::<Wide>().is_some_and(|wide| wide.0)
}

pub(super) fn toggle(ui: &UiCx, cx: &mut App) {
    let expanded = !wide(cx);
    cx.set_global(Wide(expanded));
    ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::Ui(SIDEBAR_EXPANDED.into()),
        value: json!(expanded),
    }));
}

pub fn register(reg: &mut Registry) {
    let command =
        |id: &'static str, title: &'static str, keys: &'static [&'static str], run: fn(&UiCx, &mut App)| Command {
            id,
            title,
            keys,
            run,
            section: "navigation",
            widgets: None,
        };
    reg.command(command("sidebar", "palette.sidebar", &["ctrl-b"], toggle));
    // A browser scales its pages itself.
    if cfg!(target_family = "wasm") {
        return;
    }
    reg.command(command(
        "zoom-in",
        "palette.zoom-in",
        &["ctrl-=", "ctrl-+", "ctrl-shift-=", "ctrl-shift-+"],
        |ui, _| {
            let now = zoom(ui) + 0.01;
            set(
                ui,
                STEPS
                    .into_iter()
                    .find(|step| *step > now)
                    .unwrap_or(STEPS[STEPS.len() - 1]),
            );
        },
    ));
    reg.command(command(
        "zoom-out",
        "palette.zoom-out",
        &["ctrl--", "ctrl-shift--"],
        |ui, _| {
            let now = zoom(ui) - 0.01;
            set(ui, STEPS.into_iter().rev().find(|step| *step < now).unwrap_or(STEPS[0]));
        },
    ));
    reg.command(command("zoom-reset", "palette.zoom-reset", &["ctrl-0"], |ui, _| {
        set(ui, 1.0)
    }));
}
