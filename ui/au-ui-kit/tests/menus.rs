//! Exercise the shared menu surface, including the icon gutter, dividers and disabled text.
#![cfg(not(target_family = "wasm"))]

use au_contracts::theme::ThemeMode;
use au_ui_kit::controls::{IconName, PopupMenu, menu_submenu, popup_menu, track_menu_item};
use au_ui_kit::{Tokens, t, testing::shot};
use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px, size,
};

struct MenuPreview(Entity<PopupMenu>);

impl Render for MenuPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(Tokens::get(cx).background)
            .flex()
            .items_center()
            .justify_center()
            .child(self.0.clone())
    }
}

#[test]
fn track_actions_in_light_and_dark() {
    for (name, mode) in [("menu-dark", ThemeMode::Dark), ("menu-light", ThemeMode::Light)] {
        shot(name, size(px(360.), px(310.)), mode, |window, cx| {
            let submenu = PopupMenu::build(window, cx, |menu, _, _| menu);
            let menu = PopupMenu::build(window, cx, move |menu, window, _| {
                popup_menu(menu, window)
                    .item(track_menu_item(t!("kit.menu.play"), IconName::Play, |_, _| {}))
                    .item(track_menu_item(
                        t!("kit.menu.play-next"),
                        IconName::ListArrowUp,
                        |_, _| {},
                    ))
                    .item(track_menu_item(
                        t!("kit.menu.add-to-queue"),
                        IconName::ListArrowDown,
                        |_, _| {},
                    ))
                    .separator()
                    .item(track_menu_item(t!("kit.menu.like"), IconName::Heart, |_, _| {}))
                    .item(menu_submenu(
                        t!("kit.menu.add-to-playlist"),
                        IconName::ListPlus,
                        submenu,
                    ))
                    .item(track_menu_item(t!("kit.menu.go-to-album"), IconName::Vinyl, |_, _| {}).disabled(true))
            });
            cx.new(|_| MenuPreview(menu)).into()
        });
    }
}
