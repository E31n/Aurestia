//! A single floating transport, independent of the main window's visibility.

mod bar;
mod desktop;
mod place;
mod previews;
mod shortcuts;

use au_ui_kit::{Command, Registry, UiCx};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Global, Styled as _, Subscription, open_window, transparent_black,
};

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
    const KEY: &'static str = "mini.style";

    fn preferred(ui: &UiCx) -> Self {
        match ui.engine.slices().settings.borrow().ui::<String>(Self::KEY).as_deref() {
            Some("tiny") => Self::Tiny,
            Some("artwork") => Self::Artwork,
            _ => Self::Standard,
        }
    }

    fn remember(self, ui: &UiCx) {
        use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
        if self == Self::preferred(ui) {
            return;
        }
        let name = match self {
            Self::Standard => "standard",
            Self::Tiny => "tiny",
            Self::Artwork => "artwork",
        };
        ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui(Self::KEY.into()),
            value: name.into(),
        }));
    }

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
        run: |ui, cx| {
            let style = cx
                .try_global::<Floating>()
                .map_or_else(|| Style::preferred(ui), |popup| popup.style);
            toggle(ui, style, cx);
        },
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
    _closed: Subscription,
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
    let preference = ui.clone();
    let closed = cx.on_window_closed(|cx, id| {
        // A delayed close event for a replaced widget must not clear the new choice.
        if cx
            .try_global::<Floating>()
            .and_then(|current| current.handle)
            .is_some_and(|h| h.window_id() == id)
        {
            cx.remove_global::<Floating>();
        }
    });
    cx.set_global(Floating {
        style,
        handle: None,
        _closed: closed,
    });
    let opening = open_window(place::for_style(&ui, style, cx), cx, move |window, cx| {
        // The component theme paints a rectangular root underneath the rounded
        // mini player. Override it only for this popup, after Root is installed.
        window.defer(cx, |window, cx| {
            gpui_kit::base::Root::update(window, cx, |root, _, cx| {
                root.style().background = Some(transparent_black().into());
                cx.notify();
            });
            if let Some(frame) = cx.try_global::<PopupFrame>() {
                (frame.0)(window);
            }
        });
        cx.new(|cx| Mini::with_style(ui, style, window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| match result {
            Ok((handle, _)) => {
                cx.global_mut::<Floating>().handle = Some(handle);
                style.remember(&preference);
            }
            Err(_) => {
                cx.remove_global::<Floating>();
                tracing::warn!("cannot open the mini player");
            }
        });
    })
    .detach();
}
