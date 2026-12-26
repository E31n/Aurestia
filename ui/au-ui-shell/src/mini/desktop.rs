//! Only the desktop host contributes this page. The web shell keeps its own set of settings.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{CloseAction, EngineApi, Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use au_ui_kit::controls::{ButtonVariants as _, Disableable as _, button, field, field_state, icon_button};
use au_ui_kit::{Control, IconName, Registry, SettingRow, SettingsPage, Tokens, UiCx, follow, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, px, text,
};
use serde_json::{Value, json};

use super::toggle;

pub fn desktop(reg: &mut Registry) {
    reg.settings(SettingsPage {
        id: "desktop",
        title: "mini.desktop",
        icon: "monitor",
        order: 95,
        rows: vec![
            SettingRow {
                label: "settings.playback.close-label",
                help: "settings.playback.close-help",
                control: Control::Key(SettingKey::DesktopCloseAction),
            },
            SettingRow {
                label: "mini.title",
                help: "mini.help",
                control: Control::Custom(|_, ui, _, cx| cx.new(|_| Launch(ui)).into()),
            },
            SettingRow {
                label: "mini.shortcuts",
                help: "mini.shortcuts-help",
                control: Control::Custom(|_, _, _, cx| {
                    cx.new(|cx| {
                        cx.observe_global::<Status>(|_, cx| cx.notify()).detach();
                        Shortcuts
                    })
                    .into()
                }),
            },
            SettingRow {
                label: "mini.id",
                help: "mini.id-help",
                control: Control::Custom(|_, ui, window, cx| {
                    let input = field_state(t!("mini.id"), window, cx);
                    let saved = application_id(&ui.engine.slices().settings.borrow()).to_owned();
                    input.update(cx, |state, cx| state.set_value(saved.clone(), window, cx));
                    cx.new(|cx| {
                        follow(&ui.engine.slices().settings, cx, |_, _, _| {});
                        cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
                                cx.notify();
                            }
                        })
                        .detach();
                        ApplicationId { ui, input, saved }
                    })
                    .into()
                }),
            },
            SettingRow {
                label: "settings.scrobble.discord-label",
                help: "mini.presence-help",
                control: Control::Key(SettingKey::DiscordPresence),
            },
            #[cfg(not(target_family = "wasm"))]
            SettingRow {
                label: "mini.l2d-dir",
                help: "mini.l2d-dir-help",
                control: Control::Custom(|_, ui, window, cx| {
                    let input = field_state(t!("mini.l2d-dir"), window, cx);
                    let saved = l2d_dir(&ui.engine.slices().settings.borrow()).to_owned();
                    input.update(cx, |state, cx| state.set_value(saved.clone(), window, cx));
                    cx.new(|cx| {
                        follow(&ui.engine.slices().settings, cx, |_, _, _| {});
                        cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                            if matches!(event, InputEvent::Change) {
                                cx.notify();
                            }
                        })
                        .detach();
                        L2dFolder {
                            ui,
                            input,
                            saved,
                            picker: None,
                        }
                    })
                    .into()
                }),
            },
        ],
    });
}

struct Launch(UiCx);

impl Render for Launch {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let regular = self.0.clone();
        let tiny = self.0.clone();
        div()
            .flex()
            .gap_2()
            .child(button("mini-standard", t!("mini.standard")).on_click(move |_, _, cx| toggle(&regular, false, cx)))
            .child(button("mini-tiny", t!("mini.tiny")).on_click(move |_, _, cx| toggle(&tiny, true, cx)))
    }
}

struct ApplicationId {
    ui: UiCx,
    input: Entity<InputState>,
    saved: String,
}

// The shell also builds for web, where au_platform::discord is unavailable.
const DEFAULT_APPLICATION_ID: &str = "1586247275464630294";

fn id_key() -> SettingKey {
    SettingKey::Ui("discord.application_id".into())
}

fn application_id(settings: &SettingsSlice) -> &str {
    match settings.values.get(&id_key()) {
        None | Some(Value::Null) => DEFAULT_APPLICATION_ID,
        Some(Value::String(id)) if id.trim().is_empty() => DEFAULT_APPLICATION_ID,
        Some(Value::String(id)) => id.trim(),
        Some(_) => "",
    }
}

fn valid_id(id: &str) -> bool {
    id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n != 0)
}

pub(crate) fn valid_application_id(settings: &SettingsSlice) -> bool {
    valid_id(application_id(settings))
}

impl ApplicationId {
    fn save(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (value, intent) = if id.is_empty() || id == DEFAULT_APPLICATION_ID {
            (DEFAULT_APPLICATION_ID, SettingsIntent::Reset { key: id_key() })
        } else if valid_id(id) {
            (
                id,
                SettingsIntent::Set {
                    key: id_key(),
                    value: json!(id),
                },
            )
        } else {
            return;
        };
        self.input
            .update(cx, |state, cx| state.set_value(value.to_owned(), window, cx));
        self.ui.engine.dispatch(Intent::Settings(intent));
        cx.notify();
    }
}

impl Render for ApplicationId {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.ui.engine.slices().settings.borrow();
        let current = application_id(&settings);
        if current != self.saved {
            self.saved = current.to_owned();
            self.input
                .update(cx, |state, cx| state.set_value(self.saved.clone(), window, cx));
        }
        let draft = self.input.read(cx).value();
        let invalid = !draft.trim().is_empty() && !valid_id(draft.trim());
        let reset = t!("settings.reset", name = t!("mini.id").to_string());
        let mut column = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(field(&self.input, t!("mini.id")).id("mini-id-input").w(px(196.0)))
                .child(
                    button("mini-id-save", t!("mini.save"))
                        .disabled(invalid)
                        .on_click(cx.listener(|view, _, window, cx| {
                            let draft = view.input.read(cx).value();
                            view.save(draft.trim(), window, cx);
                        })),
                )
                .child(
                    icon_button("mini-id-reset", IconName::UndoLeftRound, reset)
                        .on_click(cx.listener(|view, _, window, cx| view.save("", window, cx))),
                ),
        );
        if invalid || !valid_id(current) {
            let hint = if invalid {
                t!("mini.bad-id")
            } else {
                t!("mini.invalid-saved-id")
            };
            column = column.child(
                div()
                    .text_size(px(12.0))
                    .text_color(Tokens::get(cx).warning)
                    .child(text!(hint)),
            );
        }
        column
    }
}

#[cfg(not(target_family = "wasm"))]
fn l2d_key() -> SettingKey {
    SettingKey::Ui("home.l2d_dir".into())
}

#[cfg(not(target_family = "wasm"))]
fn l2d_dir(settings: &SettingsSlice) -> &str {
    match settings.values.get(&l2d_key()) {
        Some(Value::String(dir)) => dir.trim(),
        _ => "",
    }
}

#[cfg(not(target_family = "wasm"))]
struct L2dFolder {
    ui: UiCx,
    input: Entity<InputState>,
    saved: String,
    picker: Option<gpui_kit::Task<()>>,
}

#[cfg(not(target_family = "wasm"))]
impl L2dFolder {
    fn save(&self, raw: &str, window: &mut Window, cx: &mut Context<Self>) {
        let dir = raw.trim();
        let intent = if dir.is_empty() {
            SettingsIntent::Reset { key: l2d_key() }
        } else {
            SettingsIntent::Set {
                key: l2d_key(),
                value: json!(dir),
            }
        };
        self.input
            .update(cx, |state, cx| state.set_value(dir.to_owned(), window, cx));
        self.ui.engine.dispatch(Intent::Settings(intent));
        cx.notify();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(t!("mini.l2d-dir")),
        });
        self.picker = Some(cx.spawn(async move |view, cx| {
            let Ok(Ok(Some(mut paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.pop() else {
                return;
            };
            let Some(text) = path.to_str().map(str::to_owned) else {
                return;
            };
            let _ = view.update(cx, |view, cx| {
                view.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                    key: l2d_key(),
                    value: json!(text),
                }));
                cx.notify();
            });
        }));
    }
}

#[cfg(not(target_family = "wasm"))]
impl Render for L2dFolder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.ui.engine.slices().settings.borrow();
        let current = l2d_dir(&settings);
        if current != self.saved {
            self.saved = current.to_owned();
            self.input
                .update(cx, |state, cx| state.set_value(self.saved.clone(), window, cx));
        }
        let draft = self.input.read(cx).value();
        let missing = !draft.trim().is_empty() && !std::path::Path::new(draft.trim()).is_dir();
        let reset = t!("settings.reset", name = t!("mini.l2d-dir").to_string());
        let mut column = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(field(&self.input, t!("mini.l2d-dir")).id("mini-l2d-input").w(px(220.0)))
                .child(
                    button("mini-l2d-browse", t!("mini.l2d-browse"))
                        .on_click(cx.listener(|view, _, _, cx| view.browse(cx))),
                )
                .child(
                    button("mini-l2d-save", t!("mini.save"))
                        .disabled(missing)
                        .on_click(cx.listener(|view, _, window, cx| {
                            let draft = view.input.read(cx).value();
                            view.save(&draft, window, cx);
                        })),
                )
                .child(
                    icon_button("mini-l2d-reset", IconName::UndoLeftRound, reset)
                        .on_click(cx.listener(|view, _, window, cx| view.save("", window, cx))),
                ),
        );
        if missing {
            column = column.child(
                div()
                    .text_size(px(12.0))
                    .text_color(Tokens::get(cx).warning)
                    .child(text!(t!("mini.l2d-missing"))),
            );
        }
        column
    }
}

struct Status {
    tray: bool,
    errors: Vec<CoreError>,
    keys: BTreeMap<String, Action>,
}

impl Global for Status {}

pub fn report(tray: bool, errors: Vec<CoreError>, keys: BTreeMap<String, Action>, cx: &mut App) {
    cx.set_global(Status { tray, errors, keys });
}

struct Shortcuts;

impl Render for Shortcuts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let mut column = div().flex().flex_col().gap_1().text_size(px(12.0));
        let Some(status) = cx.try_global::<Status>() else {
            return column;
        };
        if !status.tray {
            column = column.child(div().text_color(tokens.warning).child(text!(t!("mini.no-tray"))));
        }
        for (index, (chord, action)) in status.keys.iter().enumerate() {
            let name = match action.name.as_str() {
                "app.open" => t!("mini.open"),
                "app.command" => {
                    let id = action.args["id"].as_str().unwrap_or_default();
                    Registry::get(cx)
                        .commands()
                        .iter()
                        .find(|command| command.id == id)
                        .map(|command| t!(command.title))
                        .unwrap_or_else(|| SharedString::from(id.to_owned()))
                }
                _ => SharedString::from(action.name.clone()),
            };
            column = column.child(
                div()
                    .flex()
                    .gap_4()
                    .justify_between()
                    .child(text!(id = ("mini-action", index), name))
                    .child(
                        div()
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("mini-chord", index), chord.clone())),
                    ),
            );
        }
        for (index, error) in status.errors.iter().enumerate() {
            let warning = match error.code {
                ErrorCode::Conflict => t!("mini.conflict", keys = error.message.clone()),
                ErrorCode::InvalidInput => t!("mini.invalid", keys = error.message.clone()),
                _ => t!("mini.no-shortcuts"),
            };
            column = column.child(
                div()
                    .text_color(tokens.warning)
                    .child(text!(id = ("mini-warning", index), warning)),
            );
        }
        column
    }
}

/// Dismissing the dialog without choosing does not save a choice or stop the player.
pub fn ask(engine: Arc<dyn EngineApi>, hide: fn(&Window), window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    window.open_dialog(cx, move |dialog, _, _| {
        let stay = engine.clone();
        let quit = engine.clone();
        dialog
            .title(t!("mini.close"))
            .w(px(400.0))
            .child(text!(t!("mini.close-help")))
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(button("mini-quit", t!("mini.quit")).on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        choose(quit.as_ref(), CloseAction::Quit);
                        let settings = quit.slices().settings.clone();
                        // The settings slice changes after the engine has written the choice to disk.
                        // A failed settings store must never prevent quitting.
                        cx.spawn(async move |cx| {
                            for _ in 0..50 {
                                if settings.borrow().desktop_close_action() == CloseAction::Quit {
                                    break;
                                }
                                cx.background_executor().timer(Duration::from_millis(20)).await;
                            }
                            cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }))
                    .child(
                        button("mini-tray", t!("mini.tray"))
                            .primary()
                            .on_click(move |_, window, cx| {
                                choose(stay.as_ref(), CloseAction::Tray);
                                window.close_dialog(cx);
                                hide(window);
                            }),
                    ),
            )
    });
}

fn choose(engine: &dyn EngineApi, action: CloseAction) {
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::DesktopCloseAction,
        value: json!(action),
    }));
}
