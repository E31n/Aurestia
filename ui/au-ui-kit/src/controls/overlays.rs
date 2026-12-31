use au_contracts::engine::{Notice, NoticeLevel};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::sheet::Sheet;
use gpui_kit::component::{Icon, Placement, Sizable as _, WindowExt};
use gpui_kit::{
    AnimationExt as _, App, Div, Entity, IntoElement, ParentElement as _, Pixels, SharedString, SpringPlayback,
    Styled as _, TruncateFrom, Window, div, px,
};

use crate::icons::IconName;
use crate::motion::{Category, Preset};
use crate::registry::UiCx;
use crate::{strings, t};

/// Shows a notice of the engine for a moment. When it can be undone, or something can be done about it, there is a button.
pub fn toast(notice: &Notice, ui: &UiCx, window: &mut Window, cx: &mut App) {
    let kind = match notice.level {
        NoticeLevel::Success => NotificationType::Success,
        NoticeLevel::Warning => NotificationType::Warning,
        NoticeLevel::Error => NotificationType::Error,
        _ => NotificationType::Info,
    };
    let mut toast = Notification::new()
        .message(strings::notice(&notice.key, &notice.args))
        .with_type(kind);
    if let Some(intent) = notice.action.clone() {
        let engine = ui.engine.clone();
        toast = toast.action(move |_, _, cx| {
            let (engine, intent) = (engine.clone(), intent.clone());
            super::button("toast-action", t!("kit.undo")).on_click(cx.listener(move |toast, _, window, cx| {
                engine.dispatch(intent.clone());
                toast.dismiss(window, cx);
            }))
        });
    }
    window.push_notification(toast, cx);
}

/// A panel over the page, from the right side. `Escape` and a click beside it close it, and the focus returns to where it was.
pub fn sheet(
    title: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    fill: impl Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
) {
    let title = title.into();
    window.open_sheet_at(Placement::Right, cx, move |sheet, window, cx| {
        let width = window.viewport_size().width.min(px(420.0));
        fill(sheet.title(title.clone()).size(width), window, cx)
    });
}

pub(super) const MENU_MIN_WIDTH: Pixels = px(224.);

/// Allow even a short list to scroll when the window is shorter than its rows.
pub fn popup_menu(menu: PopupMenu, window: &Window) -> PopupMenu {
    let viewport = window.viewport_size();
    let width = menu_width(window);
    menu.min_w(width.min(MENU_MIN_WIDTH))
        .max_w(width)
        // Use the available height before adding a scroll thumb on long menus.
        .max_h((viewport.height - px(32.)).max(px(1.)))
        .scrollable(true)
}

/// The label supplies the row height. GPUI still owns focus, checkmarks, shortcuts and disabled states.
pub fn menu_choice(label: impl Into<SharedString>) -> PopupMenuItem {
    menu_label(label.into(), false)
}

/// Move only the contents. The list keeps its measured width, focus and hit targets.
pub(super) fn reveal_choice(row: Div, category: Category, window: &Window, cx: &App) -> impl IntoElement + use<> {
    let mut entrance = Preset::Snappy.toward(1.0).from(0.0);
    if !category.enabled(cx) || !window.is_visible() {
        entrance = entrance.playback(SpringPlayback::Completed);
    }
    row.relative().with_spring("choice-reveal", entrance, |row, progress| {
        let left = 1.0 - progress.clamp(0.0, 1.0);
        row.top(px(-4.0 * left)).opacity(1.0 - 0.45 * left)
    })
}

pub(super) fn menu_width(window: &Window) -> Pixels {
    (window.viewport_size().width - px(24.)).clamp(px(1.), px(320.))
}

// Custom items are measured with an unconstrained width before the popup
// clamps its container. Fit the actual text as well, keeping source suffixes.
fn fitted_label(label: SharedString, native_size: bool, window: &Window, cx: &App) -> (SharedString, Pixels) {
    let rem = window.rem_size();
    // Menu and row padding plus the icon gap scale with rem. The icon (18),
    // inner text padding (12) and scrollbar clearance (14) are fixed pixels.
    let width = (menu_width(window) - rem * 1.75 - px(44.)).max(px(1.));
    let size = if native_size { rem * 0.875 } else { px(14.) };
    let style = window.text_style();
    let mut wrapper = cx.text_system().line_wrapper(style.font(), size);
    let run = style.to_run(label.len());
    let visible = wrapper.truncate_line(label, width, "…", &[run], TruncateFrom::Middle).0;
    (visible, width)
}

fn menu_label(label: SharedString, native_size: bool) -> PopupMenuItem {
    let name = label.clone();
    PopupMenuItem::element(move |window, cx| {
        let (visible, width) = fitted_label(label.clone(), native_size, window, cx);
        let row = if native_size { div() } else { div().text_size(px(14.)) };
        let row = row
            .min_w_0()
            .flex_1()
            .min_h(px(38.))
            .max_w(width + px(12.))
            .overflow_hidden()
            .flex()
            .items_center()
            .px(px(6.))
            // Keep both the beginning of a playlist name and its source suffix visible.
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .max_w(width)
                    .text_ellipsis_middle()
                    .child(visible),
            );
        reveal_choice(row, Category::Menus, window, cx)
    })
    .accessibility_label(name)
}

/// Match GPUI's submenu text metrics for actions alongside the playlist submenu.
pub fn track_menu_item(
    label: impl Into<SharedString>,
    icon: IconName,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    menu_label(label.into(), true)
        .icon(Icon::new(icon).with_size(px(18.)))
        .on_click(move |_, window, cx| run(window, cx))
}

/// A native submenu keeps keyboard navigation and hover opening. Its label is plain text,
/// so the icon gutter supplies the same 38 px minimum height as `menu_choice`.
pub fn menu_submenu(label: impl Into<SharedString>, icon: IconName, menu: Entity<PopupMenu>) -> PopupMenuItem {
    PopupMenuItem::submenu(label, menu).icon(Icon::new(icon).with_size(px(18.)).my(px(10.)).mr(px(6.)))
}

/// One line of a menu. Menus open with `.dropdown_menu(…)` on a button and `.context_menu(…)` on anything else.
pub fn menu_item(
    label: impl Into<SharedString>,
    icon: IconName,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    menu_choice(label)
        .icon(Icon::new(icon).with_size(px(18.)))
        .on_click(move |_, window, cx| run(window, cx))
}
