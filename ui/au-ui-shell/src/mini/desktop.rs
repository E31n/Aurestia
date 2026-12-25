//! Only the desktop host contributes this page. The web shell keeps its own set of settings.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use au_contracts::engine::{CloseAction, EngineApi, Intent, SettingKey, SettingsIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use au_ui_kit::controls::{ButtonVariants as _, button, field, field_state};
use au_ui_kit::{Control, Registry, SettingRow, SettingsPage, Tokens, UiCx, follow, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::InputState;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Global, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Window, div, px, text,
};
use serde_json::json;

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
                    if let Some(id) = ui
                        .engine
                        .slices()
                        .settings
                        .borrow()
                        .ui::<String>("discord.application_id")
                    {
                        input.update(cx, |state, cx| state.set_value(id, window, cx));
                    }
                    cx.new(|cx| {
                        follow(&ui.engine.slices().settings, cx, |_, _, _| {});
                        ApplicationId { ui, input }
                    })
                    .into()
                }),
            },
            SettingRow {
                label: "settings.scrobble.discord-label",
                help: "mini.presence-help",
                control: Control::Key(SettingKey::DiscordPresence),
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
}

pub(crate) fn valid_id(id: &str) -> bool {
    id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n != 0)
}

impl Render for ApplicationId {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let engine = self.ui.engine.clone();
        let input = self.input.clone();
        let current = engine
            .slices()
            .settings
            .borrow()
            .ui::<String>("discord.application_id")
            .unwrap_or_default();
        let mut column = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .gap_2()
                .items_center()
                .child(field(&self.input, t!("mini.id")).w(px(196.0)))
                .child(button("mini-id-save", t!("mini.save")).on_click(move |_, _, cx| {
                    let id = input.read(cx).value().trim().to_owned();
                    engine.dispatch(Intent::Settings(SettingsIntent::Set {
                        key: SettingKey::Ui("discord.application_id".into()),
                        value: json!(id),
                    }));
                })),
        );
        if !valid_id(&current) {
            let hint = if current.is_empty() {
                t!("mini.no-id")
            } else {
                t!("mini.bad-id")
            };
            column = column.child(
                div()
                    .text_size(px(12.0))
                    .text_color(Tokens::get(cx).ink_muted)
                    .child(text!(hint)),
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
