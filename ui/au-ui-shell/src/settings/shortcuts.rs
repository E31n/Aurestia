//! Search and edit the same effective shortcuts that the palette and shell use.

use std::time::Duration;

use au_contracts::nav::Route;
use au_ui_kit::controls::{ButtonVariants as _, Selectable as _, button, field, field_state, icon_button};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, follow, t, type_size};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, Div, Entity, Focusable as _, FontWeight, InteractiveElement as _,
    IntoElement, Keystroke, ParentElement as _, Render, Role, SharedString, Styled as _, Subscription, Task, Window,
    div, px, text,
};
use gpui_kit::{StatefulInteractiveElement as _, TestSupportExt as _};

use crate::keymap::recorder::{self, feedback};
use crate::keymap::{Bindings, Preset, Shortcut, shortcuts};

const PRESET: &str = "shortcut-preset";

pub(crate) fn open(ui: &UiCx, window: &mut Window, cx: &mut App) {
    let editor = editor(ui.clone(), true, window, cx);
    let focus = editor.read(cx).input.focus_handle(cx);
    window.open_dialog(cx, move |dialog, window, cx| {
        let tokens = *Tokens::get(cx);
        dialog
            .centered()
            .w((window.viewport_size().width - px(32.)).clamp(px(280.), px(780.)))
            .entrance(DialogEntrance::None)
            .bg(tokens.surface)
            .border_color(tokens.border)
            .text_color(tokens.ink)
            .title(t!("palette.help"))
            .child(editor.clone())
    });
    focus.focus(window, cx);
}

pub(super) fn view(_: Route, ui: UiCx, window: &mut Window, cx: &mut App) -> AnyView {
    editor(ui, false, window, cx).into()
}

fn editor(ui: UiCx, panel: bool, window: &mut Window, cx: &mut App) -> Entity<ShortcutsView> {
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
        let keys = panel.then(|| {
            let handle = window.window_handle();
            let focus = input.focus_handle(cx);
            let weak = cx.weak_entity();
            cx.intercept_keystrokes(move |event, window, cx| {
                let key = &event.keystroke;
                if window.window_handle() != handle || !focus.is_focused(window) || key.modifiers.modified() {
                    return;
                }
                match key.key.as_str() {
                    "escape" => window.close_dialog(cx),
                    "enter" => {
                        let _ = weak.update(cx, |view, cx| {
                            if let Some((entry, title, _)) = view.matches(cx).into_iter().next() {
                                record(entry.id, title, window, cx);
                            }
                        });
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            })
        });
        ShortcutsView {
            _keys: keys,
            panel,
            bindings: Bindings::load(&ui),
            ui,
            input,
            pending: None,
            notice: None,
        }
    })
}

struct ShortcutsView {
    panel: bool,
    _keys: Option<Subscription>,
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
    Preset(Preset),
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
            Change::Preset(preset) => {
                if preset == self.bindings.preset {
                    return Ok(());
                }
                self.bindings.set_preset(preset, &self.ui);
                Ok(())
            }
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
        let tokens = *Tokens::get(cx);
        let mut presets = div()
            .id("shortcut-presets")
            .role(Role::Group)
            .aria_label(t!("settings.shortcuts.preset"))
            .flex()
            .items_center()
            .gap_1()
            .rounded(px(10.))
            .p_1()
            .bg(tokens.pressable(0.06));
        for (id, label, preset) in [
            ("shortcut-normal", t!("settings.shortcuts.normal"), Preset::Normal),
            ("shortcut-vim", t!("settings.shortcuts.vim"), Preset::Vim),
        ] {
            let active = self.bindings.preset == preset;
            presets = presets.child(
                button(id, label.clone())
                    .ghost()
                    .selected(active)
                    .aria_selected(active)
                    .on_click(cx.listener(move |view, _, _, cx| {
                        let _ = view.change(PRESET, &label, Change::Preset(preset), cx);
                    })),
            );
        }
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
        let mut bar = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .items_center()
            .child(search)
            .child(presets);
        if !self.panel {
            let ui = self.ui.clone();
            bar = bar.child(
                button("settings-edit-shortcuts", t!("settings.shortcuts.panel"))
                    .on_click(move |_, window, cx| open(&ui, window, cx)),
            );
        }
        bar
    }

    fn matches(&self, cx: &App) -> Vec<(Shortcut, SharedString, Vec<String>)> {
        let query = self.input.read(cx).value().trim().to_lowercase();
        let mut rows = Vec::new();
        for command in shortcuts(Registry::get(cx)) {
            let title = t!(command.title);
            let labels = self.bindings.labels(command).collect::<Vec<_>>();
            if query.is_empty()
                || title.to_lowercase().contains(&query)
                || labels.iter().any(|key| key.to_lowercase().contains(&query))
            {
                rows.push((command, title, labels));
            }
        }
        rows.sort_by_key(|(command, _, _)| command.group);
        rows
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
            .key_context("AuButton")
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let mut body = div().flex().flex_col().w_full().gap_2().child(self.toolbar(cx));
        if self.panel || self.bindings.preset == Preset::Vim {
            let hint = match self.bindings.preset {
                Preset::Normal => t!("settings.shortcuts.hint"),
                Preset::Vim => t!("settings.shortcuts.vim-hint"),
            };
            body = body.child(
                div()
                    .text_size(type_size(13.))
                    .text_color(tokens.ink_muted)
                    .child(text!(hint)),
            );
        }
        if let Some((id, result)) = &self.notice {
            let message = match result {
                Ok(title) if *id == PRESET && self.pending.is_some() => {
                    t!("settings.shortcuts.saving-preset", name = title.to_string())
                }
                Ok(title) if *id == PRESET => t!("settings.shortcuts.applied", name = title.to_string()),
                Ok(title) if self.pending.is_some() => t!("settings.shortcuts.saving", name = title.to_string()),
                Ok(title) => t!("settings.shortcuts.updated", name = title.to_string()),
                Err(message) => message.clone(),
            };
            body = body.child(feedback(message, result.is_err(), cx));
        }
        let mut list = div().flex().flex_col().w_full();
        let mut group = None;
        for (index, (command, title, labels)) in self.matches(cx).into_iter().enumerate() {
            if group != Some(command.group) {
                group = Some(command.group);
                list = list.child(
                    div()
                        .pt_3()
                        .pb_2()
                        .text_size(type_size(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.accent_soft_ink)
                        .child(text!(id = ("shortcut-section", index), command.group.title())),
                );
            }
            list = list.child(self.row(index, command.id, title, labels, cx));
        }
        if group.is_none() {
            let empty = t!("settings.shortcuts.empty");
            list = list.child(
                div()
                    .id("shortcut-empty")
                    .role(Role::Status)
                    .aria_label(empty.clone())
                    .py_3()
                    .text_color(tokens.ink_muted)
                    .child(text!(empty)),
            );
        }
        if self.panel {
            let height = (window.viewport_size().height - px(240.)).clamp(px(96.), px(510.));
            body.child(
                div()
                    .id("shortcuts-panel")
                    .test_support()
                    .w_full()
                    .h(height)
                    .pr_3()
                    .overflow_y_scrollbar()
                    .child(list),
            )
        } else {
            body.child(list)
        }
    }
}

fn record(id: &'static str, title: SharedString, window: &mut Window, cx: &mut Context<ShortcutsView>) {
    let editor = cx.weak_entity();
    recorder::open(t!("mini.edit", name = title.to_string()), window, cx, move |key, cx| {
        editor
            .update(cx, |view, cx| view.change(id, &title, Change::Record(key), cx))
            .unwrap_or(Ok(()))
    });
}
