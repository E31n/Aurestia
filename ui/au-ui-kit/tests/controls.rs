//! Shared popup colours, compact layout, keyboard navigation and focus.
#![cfg(not(target_family = "wasm"))]

use au_contracts::theme::{Rgba, ThemeMode};
use au_theme::tokens::{Rgb, contrast_ratio};
use au_ui_kit::controls::{
    DropdownMenu as _, DropdownState, Entry, IconName, button, dropdown, dropdown_state, icon_toggle, menu_choice,
    menu_item, popup_menu,
};
use au_ui_kit::testing::theme;
use gpui_kit::component::{ActiveTheme as _, Root};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, Hsla, IntoElement, ParentElement as _, Render, Role, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

#[gpui_kit::test]
fn popup_and_keyboard_highlight_stay_opaque_and_readable(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        let mut custom = theme(ThemeMode::Dark);
        let colours = Arc::make_mut(&mut custom.tokens);
        colours.surface_raised = Rgba(0xFFFFFFC0);
        colours.surface = Rgba(0x16285688);
        colours.accent = Rgba(0xDDEEFF80);
        let rgb = |colour: Hsla| {
            let colour = gpui_kit::Rgba::from(colour);
            let [r, g, b] = [colour.r, colour.g, colour.b].map(|channel| (channel * 255.).round() as u8);
            Rgb::new(r, g, b)
        };
        for palette in [
            theme(ThemeMode::Light),
            theme(ThemeMode::Dark),
            theme(ThemeMode::Amoled),
            custom,
        ] {
            au_ui_kit::set_theme(&palette, cx);
            let theme = cx.theme();
            assert_eq!(theme.popover.a, 1.);
            assert_eq!(theme.accent.a, 1.);
            assert_ne!(theme.popover, theme.accent);
            assert!(contrast_ratio(rgb(theme.popover), rgb(theme.foreground)) >= 4.5);
            assert!(contrast_ratio(rgb(theme.accent), rgb(theme.accent_foreground)) >= 4.5);
        }
    });
}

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

struct Options {
    toggle: FocusHandle,
    pressed: Rc<Cell<bool>>,
    list: Entity<DropdownState>,
}

impl Render for Options {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pressed = self.pressed.clone();
        div()
            .flex()
            .flex_col()
            .p_2()
            .child(
                icon_toggle("options", IconName::Heart, "Options", false)
                    .track_focus(&self.toggle)
                    .on_click(move |_, _, _| pressed.set(true)),
            )
            .child(dropdown("source", &self.list, "Source", px(152.), false, cx))
    }
}

#[gpui_kit::test]
fn compact_dropdown_cancels_then_commits_and_focus_can_return_to_the_toggle(cx: &mut TestAppContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        au_ui_kit::set_theme(&theme(ThemeMode::Light), cx);
    });
    let pressed = Rc::new(Cell::new(false));
    let mut options = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let entries = (0..10)
            .map(|i| Entry::new(i.to_string(), format!("Source {i}")))
            .collect();
        let view = cx.new(|cx| Options {
            toggle: cx.focus_handle(),
            pressed: pressed.clone(),
            list: dropdown_state(entries, "7", window, cx),
        });
        options = Some(view.clone());
        Root::new(view, window, cx)
    });
    let Some(options) = options else {
        panic!("the window did not create its controls");
    };
    cx.simulate_resize(size(px(220.), px(220.)));
    frame(cx);
    let list = cx.read(|cx| options.read(cx).list.clone());
    cx.update(|window, cx| {
        list.update(cx, |list, cx| list.focus(window, cx));
    });
    frame(cx);
    for (key, value) in [("escape", "7"), ("enter", "8")] {
        cx.simulate_keystrokes("down");
        // Placement, the available list height and the scroll offset settle
        // on successive frames when the selected row starts below the fold.
        for _ in 0..3 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
        }
        cx.update(|window, _| {
            let Some(row) = gpui_kit::base::test_support::snapshots(window)
                .into_iter()
                .find(|row| row.role() == Some(Role::ListItem) && row.visible() && row.label() == Some("Source 7"))
            else {
                panic!("the menu did not open on the committed choice");
            };
            let bounds = row.bounds();
            assert!(bounds.size.width > window.find("source").bounds().size.width);
            assert!(bounds.left() >= px(0.) && bounds.right() <= px(220.));
            assert!(bounds.top() >= px(0.) && bounds.bottom() <= px(220.));
        });
        cx.simulate_keystrokes("down");
        frame(cx);
        cx.simulate_keystrokes(key);
        frame(cx);
        cx.read(|cx| assert_eq!(list.read(cx).selected_value().map(|v| v.as_str()), Some(value)));
    }
    cx.update(|window, cx| options.read(cx).toggle.clone().focus(window, cx));
    frame(cx);
    cx.update(|window, cx| window.press("space", cx));
    frame(cx);
    assert!(pressed.get());
}
