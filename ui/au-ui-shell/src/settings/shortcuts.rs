//! The Shortcuts page: every command with the keys that run it.

use au_contracts::nav::Route;
use au_ui_kit::controls::button;
use au_ui_kit::{Registry, Tokens, UiCx, follow, t, type_size};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px, text,
};

use crate::{keymap, palette};

pub(super) fn view(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        follow(&ui.engine.slices().settings, cx, |_: &mut ShortcutsView, _, cx| {
            cx.notify()
        });
        ShortcutsView(ui)
    })
    .into()
}

struct ShortcutsView(UiCx);

impl Render for ShortcutsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let bindings = keymap::Bindings::load(&self.0);
        let ui = self.0.clone();
        let edit = button("settings-edit-shortcuts", t!("palette.edit")).on_click(move |_, window, cx| {
            palette::open(&ui, palette::Recent::default(), true, window, cx);
        });
        let mut list = div().flex().flex_col().w_full().child(div().flex().pb_3().child(edit));
        let registry = Registry::get(cx);
        for (index, command) in keymap::shortcuts(registry).enumerate() {
            let title = t!(command.title);
            let mut keys = bindings.label(command.id, registry);
            if keys.is_empty() {
                keys = t!("settings.shortcuts.none").to_string();
            }
            list = list.child(
                div()
                    .id(("settings-shortcut", index))
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .justify_between()
                    .gap_2()
                    .py_3()
                    .border_t_1()
                    .border_color(tokens.border)
                    .w_full()
                    .child(
                        div()
                            .text_base()
                            .child(text!(id = ("settings-shortcut-title", index), title)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .text_size(type_size(13.))
                            .text_color(tokens.ink)
                            .rounded(px(7.))
                            .border_1()
                            .border_color(tokens.border)
                            .bg(tokens.pressable(0.06))
                            .px_2()
                            .py_1()
                            .child(text!(id = ("settings-shortcut-keys", index), keys)),
                    ),
            );
        }
        list
    }
}
