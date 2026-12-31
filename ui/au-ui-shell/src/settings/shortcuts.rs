//! Search and edit the same effective shortcuts that the palette and shell use.

use std::time::Duration;

use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, button, field, field_state, icon_button};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, t, type_size};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
    IntoElement, Keystroke, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, div, px, text,
};

use crate::keymap::{Bindings, shortcuts};
use crate::palette;

pub(super) fn view(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    let input = field_state(t!("settings.shortcuts.filter"), window, cx);
    cx.new(|cx: &mut Context<ShortcutsView>| {
        cx.subscribe(&input, |view, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                view.notice = None;
                cx.notify();
            }
        })
        .detach();
        follow(&ui.engine.slices().settings, cx, |view, _, _| {
            let saved = Bindings::load(&view.ui);
            if saved == view.bindings {
                view.pending = None;
            } else if view.pending.is_none() {
                view.bindings = saved;
                view.notice = None;
            }
        });
        ShortcutsView {
            bindings: Bindings::load(&ui),
            ui,
            input,
            pending: None,
            notice: None,
        }
    })
    .into()
}

struct ShortcutsView {
    ui: UiCx,
    input: Entity<InputState>,
    bindings: Bindings,
    pending: Option<Task<()>>,
    notice: Option<(&'static str, Result<SharedString, SharedString>)>,
}

enum Change<'a> {
    Record(&'a Keystroke),
    Clear,
    Reset,
}

impl ShortcutsView {
    fn change(
        &mut self,
        id: &'static str,
        title: &SharedString,
        change: Change<'_>,
        cx: &mut Context<Self>,
    ) -> Result<(), SharedString> {
        let result = match change {
            Change::Record(key) => self.bindings.edit(id, Some(key), &self.ui, cx),
            Change::Clear => self.bindings.clear(id, &self.ui, cx),
            Change::Reset => self.bindings.edit(id, None, &self.ui, cx),
        };
        if let Err(message) = result {
            if !matches!(change, Change::Record(_)) {
                self.notice = Some((id, Err(message.clone())));
                cx.notify();
            }
            return Err(message);
        }

        // Compose rapid edits on the draft, but report success only after the
        // settings slice confirms it. Dispatch itself has no error reply.
        self.notice = Some((id, Ok(title.clone())));
        self.pending = (self.bindings != Bindings::load(&self.ui)).then(|| {
            cx.spawn(async move |view, cx| {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                let _ = view.update(cx, |view, cx| {
                    let saved = Bindings::load(&view.ui);
                    if view.bindings != saved {
                        view.bindings = saved;
                        view.notice = Some((id, Err(t!("mini.unconfirmed"))));
                    }
                    view.pending = None;
                    cx.notify();
                });
            })
        });
        cx.notify();
        Ok(())
    }

    fn toolbar(&self, cx: &Context<Self>) -> Div {
        let ui = self.ui.clone();
        let palette =
            button("settings-edit-shortcuts", t!("settings.shortcuts.palette")).on_click(move |_, window, cx| {
                palette::open(&ui, palette::Recent::default(), true, window, cx);
            });
        let mut search = div().flex().flex_1().min_w(px(180.)).items_center().child(
            div().flex_1().min_w_0().child(
                field(&self.input, t!("settings.shortcuts.filter"))
                    .id("shortcut-filter")
                    .w_full(),
            ),
        );
        if !self.input.read(cx).value().is_empty() {
            search = search.child(
                icon_button("shortcut-filter-clear", IconName::Close, t!("settings.clear-search")).on_click(
                    cx.listener(|view, _, window, cx| {
                        view.input.update(cx, |state, cx| state.set_value("", window, cx));
                        view.input.focus_handle(cx).focus(window, cx);
                    }),
                ),
            );
        }
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .pb_3()
            .child(search)
            .child(palette)
    }

    fn row(
        &self,
        index: usize,
        id: &'static str,
        title: SharedString,
        labels: Vec<String>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let tokens = *Tokens::get(cx);
        let bound = !labels.is_empty();
        let labels = if bound {
            labels
        } else {
            vec![t!("settings.shortcuts.none").to_string()]
        };
        let name = t!("mini.binding", name = title.to_string(), keys = labels.join(", "));
        let edit_title = title.clone();
        let edit = Button::new(format!("shortcut-edit-{id}"))
            .ghost()
            .accessibility_label(name)
            .tooltip(t!("mini.edit", name = title.to_string()))
            .children(labels.into_iter().enumerate().map(|(position, label)| {
                div()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(tokens.border)
                    .bg(tokens.pressable(0.06))
                    .px_2()
                    .py_1()
                    .text_size(type_size(13.))
                    .text_color(if bound { tokens.ink } else { tokens.ink_muted })
                    .child(text!(id = ("shortcut-key", position), label))
            }))
            .on_click(cx.listener(move |_, _, window, cx| {
                record(id, edit_title.clone(), window, cx);
            }));
        let mut actions = div().flex().items_center().flex_wrap().gap_1().child(edit);
        if bound {
            let title = title.clone();
            actions = actions.child(
                icon_button(
                    format!("shortcut-clear-{id}"),
                    IconName::Close,
                    t!("mini.clear", name = title.to_string()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    let _ = view.change(id, &title, Change::Clear, cx);
                })),
            );
        }
        if self.bindings.changed(id) {
            let title = title.clone();
            actions = actions.child(
                icon_button(
                    format!("shortcut-reset-{id}"),
                    IconName::UndoLeftRound,
                    t!("palette.reset", command = title.to_string()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    let _ = view.change(id, &title, Change::Reset, cx);
                })),
            );
        }
        div()
            .id(("settings-shortcut", index))
            .flex()
            .items_center()
            .flex_wrap()
            .justify_between()
            .gap_2()
            .py_2()
            .border_t_1()
            .border_color(tokens.border)
            .w_full()
            .child(
                div()
                    .min_w_0()
                    .text_base()
                    .child(text!(id = ("settings-shortcut-title", index), title)),
            )
            .child(actions)
    }
}

impl Render for ShortcutsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut list = div().flex().flex_col().w_full().child(self.toolbar(cx));
        let mut notice = self.notice.as_ref().map(|(id, result)| {
            let message = match result {
                Ok(title) if self.pending.is_some() => t!("settings.shortcuts.saving", name = title.to_string()),
                Ok(title) => t!("settings.shortcuts.updated", name = title.to_string()),
                Err(message) => message.clone(),
            };
            (*id, feedback(message, result.is_err(), cx))
        });
        let mut empty = true;
        for (index, command) in shortcuts(Registry::get(cx)).enumerate() {
            let title = t!(command.title);
            let labels = self.bindings.labels(command).collect::<Vec<_>>();
            if !query.is_empty()
                && !title.to_lowercase().contains(&query)
                && !labels.iter().any(|key| key.to_lowercase().contains(&query))
            {
                continue;
            }
            empty = false;
            list = list.child(self.row(index, command.id, title, labels, cx));
            if let Some((_, status)) = notice.take_if(|(id, _)| *id == command.id) {
                list = list.child(status);
            }
        }
        // An edit can remove the row from a key search.
        if let Some((_, status)) = notice {
            list = list.child(status);
        }
        if empty {
            list = list.child(text!(t!("settings.shortcuts.empty")));
        }
        list
    }
}

fn feedback(message: SharedString, error: bool, cx: &App) -> impl IntoElement + use<> {
    let tokens = *Tokens::get(cx);
    div()
        .id("shortcut-status")
        .role(if error { Role::Alert } else { Role::Status })
        .aria_label(message.clone())
        .pb_2()
        .text_size(type_size(13.))
        .text_color(if error { tokens.danger } else { tokens.ink_muted })
        .child(text!(message))
}

// The shell yields to Root dialogs. Scope capture to this focus handle too, so
// Tab can still reach the close button and an exiting dialog never steals keys.
fn record(id: &'static str, title: SharedString, window: &mut Window, cx: &mut Context<ShortcutsView>) {
    let editor = cx.weak_entity();
    let dialog_title = t!("mini.edit", name = title.to_string());
    let handle = window.window_handle();
    let focus = cx.focus_handle().tab_stop(true);
    let recorder = cx.new(|cx: &mut Context<Recorder>| {
        let weak = cx.weak_entity();
        let target = focus.clone();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle || !target.is_focused(window) {
                return;
            }
            let key = &event.keystroke;
            if key.key == "tab" && !key.modifiers.control && !key.modifiers.alt && !key.modifiers.platform {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
            if key.key == "escape" && !key.modifiers.modified() {
                window.close_dialog(cx);
            } else if !key.is_modifier_key() && !key.key.is_empty() {
                match editor.update(cx, |view, cx| view.change(id, &title, Change::Record(key), cx)) {
                    Ok(Err(message)) => {
                        let _ = weak.update(cx, |view, cx| {
                            view.error = Some(message);
                            cx.notify();
                        });
                    }
                    _ => window.close_dialog(cx),
                }
            }
        });
        Recorder {
            focus: focus.clone(),
            error: None,
            _keys: keys,
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let tokens = *Tokens::get(cx);
        dialog
            .centered()
            .w(px(420.))
            .entrance(DialogEntrance::None)
            .bg(tokens.surface)
            .border_color(tokens.border)
            .title(dialog_title.clone())
            .child(recorder.clone())
    });
    focus.focus(window, cx);
}

struct Recorder {
    focus: FocusHandle,
    error: Option<SharedString>,
    _keys: Subscription,
}

impl Render for Recorder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let prompt = t!("settings.shortcuts.record");
        div()
            .id("shortcut-capture")
            .track_focus(&self.focus)
            .role(Role::Group)
            .aria_label(prompt.clone())
            .flex()
            .flex_col()
            .gap_2()
            .rounded(px(8.))
            .border_2()
            .border_color(tokens.border)
            .focus(|style| style.border_color(tokens.focus))
            .bg(tokens.pressable(0.06))
            .text_color(tokens.ink)
            .p_3()
            .child(text!(prompt))
            .children(self.error.clone().map(|message| feedback(message, true, cx)))
    }
}
