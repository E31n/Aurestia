//! Chord capture for the keyboard shortcuts panel and Settings.
use au_ui_kit::{Tokens, t, type_size};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::{
    App, AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, Keystroke, ParentElement as _,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _,
    Window, div, px, text,
};

pub(crate) fn feedback(message: SharedString, error: bool, cx: &App) -> impl IntoElement + use<> {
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
pub(crate) fn open(
    dialog_title: SharedString,
    window: &mut Window,
    cx: &mut App,
    apply: impl Fn(&Keystroke, &mut App) -> Result<(), SharedString> + 'static,
) {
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
                match apply(key, cx) {
                    Err(message) => {
                        let _ = weak.update(cx, |view, cx| {
                            view.error = Some(message);
                            cx.notify();
                        });
                    }
                    Ok(()) => window.close_dialog(cx),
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
            .test_support()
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
