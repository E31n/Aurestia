//! The Shortcuts page: every command with the keys that run it.

use au_contracts::nav::Route;
use au_ui_kit::{Registry, Tokens, UiCx, t};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px, text,
};

pub(super) fn view(_: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| ShortcutsView).into()
}

struct ShortcutsView;

impl Render for ShortcutsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let rows: Vec<(gpui_kit::SharedString, String)> = Registry::get(cx)
            .commands()
            .iter()
            .map(|command| {
                let keys = if command.keys.is_empty() {
                    t!("settings.shortcuts.none").to_string()
                } else {
                    command.keys.join(", ")
                };
                (t!(command.title), keys)
            })
            .collect();
        let mut list = div().flex().flex_col().gap_2().w_full();
        if rows.is_empty() {
            list = list.child(
                div()
                    .text_size(px(12.0))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = "settings-shortcuts-empty", t!("settings.shortcuts.empty"))),
            );
        }
        for (index, (title, keys)) in rows.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(("settings-shortcut", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .w_full()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .child(text!(id = ("settings-shortcut-title", index), title)),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("settings-shortcut-keys", index), keys)),
                    ),
            );
        }
        list
    }
}
