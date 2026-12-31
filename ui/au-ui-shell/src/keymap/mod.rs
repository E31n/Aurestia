//! Window shortcuts. The registry, the palette and Settings use the same effective keys.

mod bindings;
pub(crate) mod recorder;

use au_contracts::engine::{Intent, PlaybackIntent};
use au_contracts::nav::RouteKind;
use au_ui_kit::player_keys::{Action, BINDINGS};
use au_ui_kit::{Command, Registry, UiCx};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{App, InputPreference, KeystrokeEvent, Window};

use crate::{nav, palette, settings};
pub(crate) use bindings::{Bindings, HELP, PALETTE, Preset, Shortcut, shortcuts};

pub fn register(reg: &mut Registry) {
    let command =
        |id: &'static str, title: &'static str, keys: &'static [&'static str], run: fn(&UiCx, &mut App)| Command {
            id,
            title,
            keys,
            run,
            section: "player",
            widgets: None,
        };
    reg.command(command("mute", "palette.mute", &["m"], |ui, _| {
        let on = {
            let playback = ui.engine.slices().playback.borrow();
            !playback.dsp.muted && playback.dsp.volume > 0.0
        };
        ui.engine.dispatch(Intent::Playback(PlaybackIntent::SetMuted { on }));
    }));
    reg.command(command("seek-back", "palette.seek-back", &["left"], |ui, _| {
        seek(ui, -1);
    }));
    reg.command(command("seek-forward", "palette.seek-forward", &["right"], |ui, _| {
        seek(ui, 1);
    }));
    reg.command(command(
        "volume-down",
        "palette.volume-down",
        &["shift-left", "shift-down"],
        |ui, _| {
            volume(ui, -0.05);
        },
    ));
    reg.command(command(
        "volume-up",
        "palette.volume-up",
        &["shift-right", "shift-up"],
        |ui, _| {
            volume(ui, 0.05);
        },
    ));
    reg.command(Command {
        id: "search",
        title: "palette.search",
        section: "navigation",
        keys: &["ctrl-f"],
        widgets: None,
        run: |ui, cx| ui.nav.go(nav::route(RouteKind::Search), cx),
    });
    reg.command(Command {
        id: "lobbies",
        title: "shell.page-customise",
        section: "navigation",
        keys: &[],
        widgets: None,
        run: |ui, cx| ui.nav.go(nav::route(RouteKind::Customise), cx),
    });
    reg.command(Command {
        id: "lobby",
        title: "palette.lobby",
        section: "navigation",
        keys: &["ctrl-l"],
        widgets: None,
        run: |ui, cx| ui.nav.go(nav::route(RouteKind::Home), cx),
    });
}

fn seek(ui: &UiCx, direction: i32) {
    let seconds = ui.engine.slices().settings.borrow().playback_seek_step_s();
    let delta_ms = direction * i32::from(seconds) * 1_000;
    ui.engine
        .dispatch(Intent::Playback(PlaybackIntent::SeekBy { delta_ms }));
}

fn volume(ui: &UiCx, delta: f32) {
    let value = (ui.engine.slices().playback.borrow().dsp.volume + delta).clamp(0.0, 1.0);
    crate::player_bar::set_volume(ui, value);
}

pub(crate) fn handle(
    event: &KeystrokeEvent,
    ui: &UiCx,
    recent: &palette::Recent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let stroke = &event.keystroke;
    if matches!(event.input_preference, InputPreference::CharacterInput) || stroke.is_modifier_key() {
        return false;
    }
    let modifiers = stroke.modifiers;
    if !modifiers.modified()
        && matches!(
            stroke.key.as_str(),
            "left" | "right" | "up" | "down" | "home" | "end" | "enter"
        )
        && event.context_stack.iter().any(|context| context.contains("CoverGrid"))
    {
        return false;
    }
    let key = bindings::chord(stroke, cx);
    // Sliders own movement keys, but are not text fields. A slider which
    // keeps focus after a drag must not swallow playback or panel commands.
    let input = window.has_focused_input(cx)
        || event.context_stack.iter().any(|context| {
            context.contains("Input")
                && (!context.get("mode").is_some_and(|mode| mode.as_str() == "range")
                    || matches!(
                        stroke.key.as_str(),
                        "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown"
                    ))
        });
    if input && !modifiers.control && !modifiers.platform && !modifiers.alt {
        return false;
    }

    let bindings = Bindings::load(ui);
    let registry = Registry::get(cx);
    let id = shortcuts(registry)
        .find(|entry| bindings.keys(*entry).any(|bound| bound == key))
        .map(|entry| entry.id);
    match id {
        Some(PALETTE) => palette::open(ui, recent.clone(), window, cx),
        Some(HELP) => settings::shortcuts::open(ui, window, cx),
        Some("search") if ui.nav.current(cx).kind == RouteKind::Search && key == "ctrl-f" => return false,
        Some(id) => {
            let Some(binding) = BINDINGS.iter().find(|binding| binding.id == id) else {
                return Registry::run(id, None, ui, cx).is_ok();
            };
            let current = ui.nav.current(cx).kind;
            if input || current == RouteKind::Player {
                return false;
            }
            let target = match binding.action {
                Action::ToggleLyrics => RouteKind::Lyrics,
                Action::ToggleQueue => RouteKind::Queue,
                Action::ToggleVisualizer => RouteKind::Visualizer,
                _ => return false,
            };
            if current != target {
                ui.nav.go(nav::route(target), cx);
            }
        }
        // A shell embedded with only a page registry still has its original transport key.
        None if key == "space" && !registry.commands().iter().any(|command| command.id == "play-pause") => {
            ui.engine.dispatch(Intent::Playback(PlaybackIntent::Toggle));
        }
        None => return false,
    }
    true
}
