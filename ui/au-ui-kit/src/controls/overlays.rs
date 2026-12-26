use au_contracts::engine::{Notice, NoticeLevel};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::sheet::Sheet;
use gpui_kit::component::{Icon, Placement, WindowExt};
use gpui_kit::{App, SharedString, Window, px};

use crate::icons::IconName;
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

/// One line of a menu. Menus open with `.dropdown_menu(…)` on a button and `.context_menu(…)` on anything else.
pub fn menu_item(
    label: impl Into<SharedString>,
    icon: IconName,
    run: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(Icon::new(icon))
        .on_click(move |_, window, cx| run(window, cx))
}
