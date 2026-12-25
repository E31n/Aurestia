//! What the user changes about the frame itself: how wide the rail is and how large everything is drawn.

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use au_ui_kit::{Command, Registry, UiCx};
use gpui_kit::{App, Global};
use serde_json::json;

/// Whether the rail shows words. The app always opens with icons only, so this is not kept.
#[derive(Clone, Copy, Default)]
pub(super) struct Wide(pub bool);

impl Global for Wide {}

/// The zoom the window is drawn in at this moment, set by the app that owns the window.
#[derive(Clone, Copy)]
pub struct Zoomed(pub f32);

impl Global for Zoomed {}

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

/// Only looks: touching the global would draw the frame again, for ever.
pub(super) fn wide(cx: &App) -> bool {
    cx.try_global::<Wide>().is_some_and(|wide| wide.0)
}

pub(super) fn toggle(cx: &mut App) {
    let wide = wide(cx);
    cx.set_global(Wide(!wide));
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
    reg.command(command("sidebar", "palette.sidebar", &["ctrl-b"], |_, cx| toggle(cx)));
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
