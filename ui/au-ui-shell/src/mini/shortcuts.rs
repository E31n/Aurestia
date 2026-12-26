//! Desktop shortcuts are saved as complete action maps. Clearing the last key must
//! persist an empty map, while resetting removes the setting altogether.

use std::collections::BTreeMap;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::Action;
use au_contracts::nav::Route;
use au_ui_kit::controls::{
    DropdownMenu as _, IconSized as _, button, field, field_state, icon_button, menu_item, popup_menu,
};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, t};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    Anchor, AnyView, App, AppContext as _, Context, Entity, Focusable as _, Global, IntoElement, ParentElement as _,
    Render, SharedString, Styled as _, Window, div, px, text,
};
use serde_json::json;

type Keys = BTreeMap<String, Action>;
type Validate = dyn Fn(&str, &Keys) -> Result<(), CoreError>;
const SETTING: &str = "desktop.shortcuts";

struct Status {
    tray: bool,
    defaults: Keys,
    keys: Keys,
    errors: Vec<CoreError>,
    validate: Box<Validate>,
    apply: Box<dyn Fn(Keys) -> Vec<CoreError>>,
}

impl Global for Status {}

/// Keep the native manager on the desktop event loop, independent of the settings page.
pub fn connect_shortcuts(
    tray: bool,
    settings: &SettingsSlice,
    defaults: Keys,
    validate: impl Fn(&str, &Keys) -> Result<(), CoreError> + 'static,
    apply: impl Fn(Keys) -> Vec<CoreError> + 'static,
    cx: &mut App,
) {
    let keys = settings.ui(SETTING).unwrap_or_else(|| defaults.clone());
    let errors = apply(keys.clone());
    cx.set_global(Status {
        tray,
        defaults,
        keys,
        errors,
        validate: Box::new(validate),
        apply: Box::new(apply),
    });
}

pub fn tray_ready(available: bool, cx: &mut App) {
    cx.global_mut::<Status>().tray = available;
}

/// Only activate persisted edits, including resets and changes from other settings views.
pub fn sync_shortcuts(settings: &SettingsSlice, cx: &mut App) {
    let Some(status) = cx.try_global::<Status>() else {
        return;
    };
    let keys = settings.ui(SETTING).unwrap_or_else(|| status.defaults.clone());
    if keys != status.keys {
        let status = cx.global_mut::<Status>();
        status.errors = (status.apply)(keys.clone());
        status.keys = keys;
    }
}

pub(super) fn view(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = field_state(t!("mini.chord"), window, cx);
    cx.new(|cx: &mut Context<Editor>| {
        cx.observe_global::<Status>(|editor, cx| {
            if editor.pending.as_ref() == Some(&cx.global::<Status>().keys) {
                editor.pending = None;
                editor.confirmation = None;
            }
            cx.notify();
        })
        .detach();
        cx.subscribe_in(&input, window, |this, _, event: &InputEvent, _, cx| match event {
            InputEvent::PressEnter { .. } => this.save(cx),
            InputEvent::Change => {
                this.error = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        Editor {
            ui,
            input,
            pending: None,
            confirmation: None,
            editing: None,
            error: None,
        }
    })
    .into()
}

#[derive(Clone)]
struct Row {
    action: Action,
    chord: Option<String>,
    default: Option<String>,
}

impl Status {
    fn rows(&self, draft: Option<&Keys>) -> Vec<Row> {
        // Keep cleared built-ins editable. Retain extra bindings, even when two
        // chords point at the same action or carry different widget grants.
        let mut remaining = draft.unwrap_or(&self.keys).clone();
        let mut rows = Vec::new();
        for (default, action) in &self.defaults {
            let chord = if remaining.get(default) == Some(action) {
                Some(default.clone())
            } else {
                remaining.iter().find(|(_, a)| *a == action).map(|(key, _)| key.clone())
            };
            if let Some(key) = &chord {
                remaining.remove(key);
            }
            rows.push(Row {
                action: action.clone(),
                chord,
                default: Some(default.clone()),
            });
        }
        rows.extend(remaining.into_iter().map(|(chord, action)| Row {
            action,
            chord: Some(chord),
            default: None,
        }));
        rows
    }

    fn change(
        &self,
        draft: Option<&Keys>,
        row: &Row,
        replacement: Option<&str>,
    ) -> Result<(Keys, SettingsIntent), SharedString> {
        let mut keys = draft.unwrap_or(&self.keys).clone();
        if let Some(old) = &row.chord {
            if keys.get(old) != Some(&row.action) {
                return Err(t!("mini.changed"));
            }
            keys.remove(old);
        }
        if let Some(chord) = replacement {
            if chord.is_empty() {
                return Err(t!("mini.enter-chord"));
            }
            (self.validate)(chord, &keys).map_err(|e| warning(&e))?;
            keys.insert(chord.to_owned(), row.action.clone());
        }
        let key = SettingKey::Ui(SETTING.into());
        if keys == self.defaults {
            return Ok((keys, SettingsIntent::Reset { key }));
        }
        let value = json!(keys);
        key.check(&value).map_err(|_| t!("palette.full"))?;
        Ok((keys, SettingsIntent::Set { key, value }))
    }
}

fn warning(error: &CoreError) -> SharedString {
    match error.code {
        ErrorCode::Conflict => t!("mini.conflict", keys = error.message.clone()),
        ErrorCode::InvalidInput => t!("mini.invalid", keys = error.message.clone()),
        _ => t!("mini.no-shortcuts"),
    }
}

fn title(action: &Action, cx: &App) -> SharedString {
    match action.name.as_str() {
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
    }
}

struct Editor {
    ui: UiCx,
    input: Entity<InputState>,
    // Compose consecutive edits locally while the store is writing. Only the
    // confirmed settings snapshot is allowed to change native registrations.
    pending: Option<Keys>,
    confirmation: Option<gpui_kit::Task<()>>,
    editing: Option<Row>,
    error: Option<SharedString>,
}

impl Editor {
    fn stage(&mut self, keys: Keys, cx: &mut Context<Self>) {
        self.pending = Some(keys);
        // Settings dispatch has no error reply. If confirmation never arrives, return
        // to the registered map. A late settings snapshot is still applied normally.
        self.confirmation = Some(cx.spawn(async move |editor, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(5)).await;
            let _ = editor.update(cx, |editor, cx| {
                if let Some(draft) = editor.pending.take()
                    && draft != cx.global::<Status>().keys
                {
                    editor.error = Some(t!("mini.unconfirmed"));
                    editor.editing = None;
                    cx.notify();
                }
            });
        }));
    }

    fn edit(&mut self, row: Row, window: &mut Window, cx: &mut Context<Self>) {
        self.editing = Some(row);
        self.error = None;
        self.input.update(cx, |state, cx| state.set_value("", window, cx));
        self.input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self.error = None;
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(row) = self.editing.clone() else { return };
        let draft = self.input.read(cx).value();
        self.change(&row, Some(draft.trim()), cx);
    }

    fn change(&mut self, row: &Row, replacement: Option<&str>, cx: &mut Context<Self>) {
        match cx.global::<Status>().change(self.pending.as_ref(), row, replacement) {
            Ok((draft, intent)) => {
                self.stage(draft, cx);
                self.ui.engine.dispatch(Intent::Settings(intent));
                self.finish(cx);
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    fn add(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let weak = cx.weak_entity();
        button("global-add", t!("mini.add")).dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
            let mut menu = popup_menu(menu, window);
            for command in Registry::get(cx).commands() {
                let weak = weak.clone();
                let id = command.id;
                menu = menu.item(menu_item(t!(command.title), IconName::Add, move |window, cx| {
                    let action = Action {
                        args: json!({"id": id}),
                        ..Action::new("app.command")
                    };
                    let _ = weak.update(cx, |editor, cx| {
                        editor.edit(
                            Row {
                                action,
                                chord: None,
                                default: None,
                            },
                            window,
                            cx,
                        )
                    });
                }));
            }
            menu
        })
    }

    fn row(&self, row: Row, index: usize, cx: &Context<Self>) -> impl IntoElement + use<> {
        let name = title(&row.action, cx);
        let chord = row
            .chord
            .clone()
            .map(SharedString::from)
            .unwrap_or_else(|| t!("settings.shortcuts.none"));
        let edit = row.clone();
        let mut line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(text!(id = ("mini-action", index), name.clone())),
            )
            .child(
                button(format!("global-edit-{index}"), chord.clone())
                    .accessibility_label(t!("mini.binding", name = name.to_string(), keys = chord.to_string()))
                    .on_click(cx.listener(move |editor, _, window, cx| editor.edit(edit.clone(), window, cx))),
            );
        if row.chord.is_some() {
            let clear = row.clone();
            line = line.child(
                icon_button(
                    format!("global-clear-{index}"),
                    IconName::Close,
                    t!("mini.clear", name = name.to_string()),
                )
                .sized(px(26.), px(15.))
                .on_click(cx.listener(move |editor, _, _, cx| editor.change(&clear, None, cx))),
            );
        }
        if row.default.is_some() && row.default != row.chord {
            line = line.child(
                icon_button(
                    format!("global-restore-{index}"),
                    IconName::UndoLeftRound,
                    t!("settings.reset", name = name.to_string()),
                )
                .sized(px(26.), px(15.))
                .on_click(cx.listener(move |editor, _, _, cx| editor.change(&row, row.default.as_deref(), cx))),
            );
        }
        line
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let mut column = div()
            .flex()
            .flex_col()
            .w(px(350.))
            .max_w_full()
            .gap_1()
            .text_size(px(12.));
        let Some(status) = cx.try_global::<Status>() else {
            return column;
        };
        if !status.tray {
            column = column.child(div().text_color(tokens.warning).child(text!(t!("mini.no-tray"))));
        }
        for (i, row) in status.rows(self.pending.as_ref()).into_iter().enumerate() {
            column = column.child(self.row(row, i, cx));
        }
        if let Some(row) = &self.editing {
            let name = title(&row.action, cx);
            column = column.child(text!(t!("mini.edit", name = name.to_string()))).child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .child(field(&self.input, t!("mini.chord")).id("global-input").w(px(176.)))
                    .child(
                        button("global-save", t!("mini.save"))
                            .on_click(cx.listener(|editor, _, _, cx| editor.save(cx))),
                    )
                    .child(
                        icon_button("global-cancel", IconName::Close, t!("mini.cancel"))
                            .on_click(cx.listener(|editor, _, _, cx| editor.finish(cx))),
                    ),
            );
        } else {
            column = column.child(div().flex().flex_wrap().gap_2().pt_1().child(self.add(cx)).child(
                button("global-reset", t!("mini.reset")).on_click(cx.listener(|editor, _, _, cx| {
                    editor.stage(cx.global::<Status>().defaults.clone(), cx);
                    editor.ui.engine.dispatch(Intent::Settings(SettingsIntent::Reset {
                        key: SettingKey::Ui(SETTING.into()),
                    }));
                    editor.finish(cx);
                })),
            ));
        }
        for (index, message) in self
            .error
            .clone()
            .into_iter()
            .chain(status.errors.iter().map(warning))
            .enumerate()
        {
            column = column.child(
                div()
                    .text_color(tokens.warning)
                    .child(text!(id = ("mini-warning", index), message)),
            );
        }
        if status.errors.iter().any(|e| e.code == ErrorCode::Conflict) {
            column = column.child(button("global-retry", t!("mini.retry")).on_click(|_, _, cx| {
                let status = cx.global_mut::<Status>();
                status.errors = (status.apply)(status.keys.clone());
            }));
        }
        column
    }
}
