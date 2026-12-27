//! The strip at the top: where you are and where you came from, the search in the middle, the window buttons.
//!
//! On Windows everything in this strip moves the window unless it covers the strip for the mouse (`occlude`).
//! A button that does not is never told about its clicks.

use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::backdrop::{FrostLevel, frosted};
use au_ui_kit::controls::{Disableable, Field, Selectable as _, field, icon_button};
use au_ui_kit::{IconName, Registry, Tokens, t, top_field, type_size};
#[cfg(not(target_os = "macos"))]
use gpui_kit::component::TitleBar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, TestSupportExt as _, Window, div, px, text,
};
#[cfg(target_os = "windows")]
use gpui_kit::{StatefulInteractiveElement as _, WindowControlArea, white};

use super::frame;
use super::shell::Shell;
use crate::keymap::{Bindings, PALETTE};
use crate::settings::updates;
use crate::{nav, palette};

const HEIGHT: f32 = 48.0;

/// `wide` is whether the rail shows words, or nothing where there is no rail.
pub(super) fn draw(
    shell: &Shell,
    route: &Route,
    frosted_frame: bool,
    wide: Option<bool>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let tokens = *Tokens::get(cx);
    let width = f32::from(window.viewport_size().width);
    let rail = wide.filter(|_| width >= 1100.0).map(|wide| {
        let label = if wide {
            t!("shell.sidebar-close")
        } else {
            t!("shell.sidebar-open")
        };
        icon_button("shell-sidebar", IconName::Sidebar, label)
            .aria_expanded(wide)
            .on_click(|_, _, cx| frame::toggle(cx))
    });
    let back = icon_button("shell-back", IconName::ArrowLeft, t!("shell.back"))
        .disabled(!shell.ui.nav.can_go_back(cx))
        .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
            shell.go_back(cx);
        }));
    let forward = icon_button("shell-forward", IconName::ArrowRight, t!("shell.forward"))
        .disabled(!shell.can_go_forward())
        .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
            shell.go_forward(cx);
        }));
    let mut buttons = div()
        .id("shell-top-left")
        .test_support()
        .occlude()
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .children(rail);
    if width >= 300. {
        buttons = buttons.child(back);
    }
    if width >= 350. {
        buttons = buttons.child(forward);
    }
    // The search page needs no name next to its search box.
    let page_field = (wide.is_some() && route.kind == RouteKind::Search)
        .then(|| top_field::offered(cx))
        .flatten();
    let heading = (page_field.is_none() && width >= 480.).then(|| {
        div()
            .min_w_0()
            .truncate()
            .text_base()
            .font_weight(FontWeight::MEDIUM)
            .text_color(tokens.ink_muted)
            .child(text!(nav::title(route.kind)))
    });
    // Balance the sides when space permits. The actions keep their intrinsic width before the heading.
    let side = || div().flex().flex_1().h_full().items_center();
    let star = (width >= 440.).then(|| {
        div().flex().flex_shrink_0().w(px(40.0)).justify_center().child(
            Icon::new(IconName::AurestiaStar)
                .with_size(px(22.0))
                .text_color(super::mark(&tokens)),
        )
    });
    let left = side()
        .min_w(px(if wide.is_some() { 112. } else { 0. }))
        .gap(px(6.))
        .children(star)
        .child(buttons)
        .children(heading);
    let mut actions = div().occlude().flex().flex_shrink_0().items_center().gap(px(4.));
    let middle = if wide.is_some() {
        div()
            .occlude()
            .flex()
            .flex_shrink(1.0)
            .min_w_0()
            .w(px((width - 480.0).clamp(180.0, 420.0)))
            .child(match page_field {
                Some((input, label)) => page_search(&input, label, &tokens).into_any_element(),
                None => search_bar(shell, frosted_frame, &tokens, cx).into_any_element(),
            })
    } else {
        actions = actions.child(
            icon_button("shell-search", IconName::Search, t!("shell.nav-search")).on_click(
                cx.listener(|shell, _: &ClickEvent, _, cx| shell.ui.nav.go(nav::route(RouteKind::Search), cx)),
            ),
        );
        div()
    };
    let selected = route.kind == RouteKind::Settings;
    let settings = icon_button("shell-settings", IconName::Settings, nav::title(RouteKind::Settings))
        .selected(selected)
        .aria_selected(selected)
        .on_click(cx.listener(|shell, _: &ClickEvent, _, cx| {
            if shell.ui.nav.current(cx).kind != RouteKind::Settings {
                shell.ui.nav.go(nav::route(RouteKind::Settings), cx);
            }
        }));
    let compact = width < 420. + 9. * f32::from(window.rem_size());
    let actions = actions
        .children(updates::title_action(&shell.ui, compact, cx))
        .child(settings);
    let right = side().justify_end().child(actions);
    #[cfg(target_os = "windows")]
    let right = right.child(window_buttons(&tokens, window));
    let content = div()
        .flex()
        .size_full()
        .items_center()
        .gap(px(if wide.is_some() { 10. } else { 2. }))
        .child(left)
        .child(middle)
        .child(right);

    let edge = tokens.border;
    let mut bar: gpui_kit::Stateful<Div> = div().id("shell-top-bar");
    bar = bar.relative().flex_shrink_0().overflow_hidden();
    if frosted_frame {
        bar = bar.child(frosted(FrostLevel::Sheet));
    } else {
        bar = bar.bg(tokens.surface);
    }
    #[cfg(not(target_os = "macos"))]
    let strip = TitleBar::new()
        .window_controls(!cfg!(target_os = "windows"))
        .h(px(HEIGHT))
        .pl(px(8.0))
        .border_color(edge)
        .bg(tokens.background.opacity(0.0))
        .child(content);
    #[cfg(target_os = "macos")]
    let strip = div()
        .relative()
        .h(px(HEIGHT))
        .px_2()
        .border_b_1()
        .border_color(edge)
        .child(content);
    bar.child(strip).test_support().into_any_element()
}

/// The field of the search page, in the place and size of the search that opens the palette.
fn page_search(input: &Entity<InputState>, label: SharedString, tokens: &Tokens) -> Field {
    let glass = Icon::new(IconName::Search)
        .with_size(px(14.0))
        .text_color(tokens.ink_subtle);
    field(input, label)
        .id("shell-search")
        .prefix(glass)
        .quiet()
        .w_full()
        .h(px(32.0))
        .text_size(type_size(13.0))
}

/// Opens the palette, which finds songs, pages and commands.
fn search_bar(shell: &Shell, frosted_frame: bool, tokens: &Tokens, cx: &mut Context<Shell>) -> Button {
    let keys = SharedString::from(Bindings::load(&shell.ui).label(PALETTE, Registry::get(cx)));
    let label = t!("shell.search-bar");
    let content = div()
        .flex()
        .w_full()
        .min_w_0()
        .items_center()
        .gap_2()
        .text_size(type_size(13.0))
        .text_color(tokens.ink_muted)
        .child(Icon::new(IconName::Search).with_size(px(14.0)))
        .child(div().flex_1().min_w_0().truncate().child(label.clone()))
        .child(
            div()
                .flex_shrink_0()
                .text_size(type_size(12.0))
                .text_color(tokens.ink_subtle)
                .child(keys),
        );
    let (ground, edge) = if frosted_frame {
        (tokens.ink.opacity(0.06), tokens.border)
    } else {
        (tokens.surface_raised, tokens.border)
    };
    Button::new("shell-search")
        .ghost()
        .accessibility_label(label)
        .child(content)
        .w_full()
        .h(px(32.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(edge)
        .bg(ground)
        .on_click(cx.listener(|shell, _: &ClickEvent, window, cx| {
            palette::open(&shell.ui, shell.recent.clone(), false, window, cx);
        }))
}

/// As wide as Windows draws them itself. Windows also presses them: it asks what lies under the mouse.
#[cfg(target_os = "windows")]
fn window_buttons(tokens: &Tokens, window: &Window) -> Div {
    use gpui_kit::component::IconName as Sign;
    let middle = if window.is_maximized() {
        (Sign::WindowRestore, t!("shell.window-restore"))
    } else {
        (Sign::WindowMaximize, t!("shell.window-maximise"))
    };
    let buttons = [
        (
            "minimize",
            WindowControlArea::Min,
            Sign::WindowMinimize,
            t!("shell.window-minimise"),
        ),
        ("maximize", WindowControlArea::Max, middle.0, middle.1),
        (
            "close",
            WindowControlArea::Close,
            Sign::WindowClose,
            t!("shell.window-close"),
        ),
    ];
    let button_width = if window.viewport_size().width < px(350.) {
        34.
    } else {
        46.
    };
    let mut group = div().flex().flex_shrink_0().h_full().ml(px(6.));
    for (id, area, sign, label) in buttons {
        let (under, ink) = match area {
            WindowControlArea::Close => (tokens.danger, white()),
            _ => (tokens.hover, tokens.ink),
        };
        group = group.child(
            div()
                .id(id)
                .role(gpui_kit::Role::Button)
                .aria_label(label)
                .occlude()
                .window_control_area(area)
                .flex()
                .w(px(button_width))
                .h_full()
                .items_center()
                .justify_center()
                .text_color(tokens.ink_muted)
                .hover(move |style| style.bg(under).text_color(ink))
                .child(Icon::new(sign).small()),
        );
    }
    group
}
