//! Shared menus keep native navigation and semantics with taller rows.
#![cfg(not(target_family = "wasm"))]

use au_contracts::theme::ThemeMode;
use au_ui_kit::controls::{DropdownMenu as _, IconName, button, menu_choice, menu_item, popup_menu};
use au_ui_kit::testing::theme;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, px, size,
};
use std::cell::Cell;
use std::rc::Rc;

struct Menu(Rc<Cell<bool>>);

impl Render for Menu {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let picked = self.0.clone();
        div()
            .flex()
            .items_start()
            .p_2()
            .child(button("open-menu", "Actions").dropdown_menu(move |menu, window, _| {
                let picked = picked.clone();
                popup_menu(menu, window)
                    .item(menu_choice("Unavailable").disabled(true))
                    .separator()
                    .item(menu_item("Reload", IconName::Refresh, move |_, _| picked.set(true)))
            }))
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
fn menu_rows_are_roomy_and_keyboard_skips_disabled_items(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        au_ui_kit::set_theme(&theme(ThemeMode::Dark), cx);
    });
    let picked = Rc::new(Cell::new(false));
    let (_, cx) = cx.add_window_view(|window, cx| Root::new(cx.new(|_| Menu(picked.clone())), window, cx));
    cx.simulate_resize(size(px(320.), px(400.)));
    frame(cx);
    cx.update(|window, cx| window.click("open-menu", cx));
    frame(cx);
    cx.update(|window, _| {
        let item = window.find(2_usize);
        assert_eq!(item.label(), Some("Reload"));
        let row = item.bounds();
        assert!(row.size.height >= px(36.));
        assert!(row.left() >= px(0.) && row.right() <= px(320.));
    });
    cx.simulate_keystrokes("down enter");
    frame(cx);
    assert!(picked.get());
}
