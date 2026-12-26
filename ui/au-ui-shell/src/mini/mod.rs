//! A single floating transport, independent of the main window's visibility.

mod bar;
mod desktop;
mod place;
mod previews;
mod shortcuts;

use au_ui_kit::{Command, Registry, UiCx};
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Global, open_window};

pub use self::bar::Mini;
pub(crate) use self::desktop::valid_application_id;
pub use self::desktop::{ask, desktop};
pub use self::place::{options, remember};
pub use self::shortcuts::{connect_shortcuts, sync_shortcuts, tray_ready};

pub fn register(reg: &mut Registry) {
    if !reg.pages().iter().any(|page| page.id == "desktop") {
        return;
    }
    reg.command(Command {
        id: "mini-player",
        title: "mini.title",
        section: "player",
        keys: &[],
        widgets: None,
        run: |ui, cx| toggle(ui, false, cx),
    });
    reg.command(Command {
        id: "desktop-quit",
        title: "mini.quit",
        section: "app",
        keys: &[],
        widgets: None,
        run: |_, cx| cx.quit(),
    });
}

struct Floating {
    tiny: bool,
    handle: Option<AnyWindowHandle>,
}

impl Global for Floating {}

fn toggle(ui: &UiCx, tiny: bool, cx: &mut App) {
    if let Some(current) = cx.try_global::<Floating>() {
        let same_size = current.tiny == tiny;
        let Some(handle) = current.handle else { return };
        if handle.update(cx, |_, window, _| window.remove_window()).is_ok() && same_size {
            return;
        }
    }
    let ui = ui.clone();
    cx.set_global(Floating { tiny, handle: None });
    let opening = open_window(options(&ui, tiny, cx), cx, move |window, cx| {
        cx.new(|cx| Mini::new(ui, tiny, window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| match result {
            Ok((handle, _)) => cx.global_mut::<Floating>().handle = Some(handle),
            Err(_) => {
                cx.remove_global::<Floating>();
                tracing::warn!("cannot open the mini player");
            }
        });
    })
    .detach();
}
