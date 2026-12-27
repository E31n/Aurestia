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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Standard,
    Tiny,
    Artwork,
}

impl Style {
    fn bar(tiny: bool) -> Self {
        if tiny { Self::Tiny } else { Self::Standard }
    }
}

struct PopupFrame(fn(&gpui_kit::Window));
impl Global for PopupFrame {}

/// The desktop host owns native window styling.
pub fn set_popup_frame(apply: fn(&gpui_kit::Window), cx: &mut App) {
    cx.set_global(PopupFrame(apply));
}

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
        run: |ui, cx| toggle(ui, Style::Standard, cx),
    });
    reg.command(Command {
        id: "mini-artwork",
        title: "mini.artwork-title",
        section: "player",
        keys: &[],
        widgets: None,
        run: |ui, cx| toggle(ui, Style::Artwork, cx),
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
    style: Style,
    handle: Option<AnyWindowHandle>,
}

impl Global for Floating {}

fn toggle(ui: &UiCx, style: Style, cx: &mut App) {
    if let Some(current) = cx.try_global::<Floating>() {
        let same_size = current.style == style;
        let Some(handle) = current.handle else { return };
        if handle.update(cx, |_, window, _| window.remove_window()).is_ok() && same_size {
            return;
        }
    }
    let ui = ui.clone();
    cx.set_global(Floating { style, handle: None });
    let opening = open_window(place::for_style(&ui, style, cx), cx, move |window, cx| {
        if let Some(frame) = cx.try_global::<PopupFrame>() {
            (frame.0)(window);
        }
        cx.new(|cx| Mini::with_style(ui, style, window, cx))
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
