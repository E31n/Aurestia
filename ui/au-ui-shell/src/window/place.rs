//! Where the window goes and how big it is. Kept under the open `ui.window` setting.

use std::rc::Rc;

use au_ui_kit::{UiCx, t};
use gpui_kit::{
    App, Bounds, Pixels, PlatformDisplay, Size, TitlebarOptions, Window, WindowBounds, WindowOptions, point, px,
};
use serde::{Deserialize, Serialize};

/// The size a window opens at when nothing was remembered.
pub const DEFAULT_SIZE: Size<Pixels> = Size {
    width: px(1280.0),
    height: px(800.0),
};
const MIN_SIDE: f32 = 240.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WindowPlace {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    #[serde(default)]
    maximized: bool,
    #[serde(default)]
    display: Option<String>,
}

impl WindowPlace {
    /// The window as it stands now, if its bounds make sense to remember.
    ///
    /// They are kept as they are without zoom, because the window opens before it is zoomed.
    pub(super) fn of(window: &Window, cx: &App) -> Option<Self> {
        let zoom = au_ui_kit::Zoomed::now(cx);
        let (bounds, maximized) = match window.window_bounds() {
            WindowBounds::Windowed(bounds) => (bounds, false),
            WindowBounds::Maximized(bounds) => (bounds, true),
            WindowBounds::Fullscreen(bounds) => (bounds, false),
        };
        let (x, y, width, height) = (
            f32::from(bounds.origin.x) * zoom,
            f32::from(bounds.origin.y) * zoom,
            f32::from(bounds.size.width) * zoom,
            f32::from(bounds.size.height) * zoom,
        );
        if ![x, y, width, height].into_iter().all(f32::is_finite) || width < MIN_SIDE || height < MIN_SIDE {
            return None;
        }
        let display: Option<Rc<dyn PlatformDisplay>> = window.display(cx);
        let display = display.and_then(|display| display.uuid().ok()).map(|id| id.to_string());
        Some(Self {
            x,
            y,
            width,
            height,
            maximized,
            display,
        })
    }
}

/// The options a window of Aurestia opens with: its remembered place, and its own title bar on Windows and Linux.
pub fn window_options(ui: &UiCx, cx: &App) -> WindowOptions {
    let settings = ui.engine.slices().settings.borrow().clone();
    let saved = settings.ui::<WindowPlace>("window");
    let mut options = WindowOptions {
        window_bounds: Some(restore(saved, cx)),
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    {
        options.titlebar = Some(TitlebarOptions {
            title: Some(t!("shell.app-title")),
            appears_transparent: false,
            traffic_light_position: None,
        });
    }
    #[cfg(not(target_os = "macos"))]
    {
        options.titlebar = Some(TitlebarOptions {
            title: Some(t!("shell.app-title")),
            ..gpui_kit::component::TitleBar::title_bar_options()
        });
        options.app_owns_titlebar_drag = true;
        #[cfg(target_os = "linux")]
        {
            options.window_decorations = Some(gpui_kit::WindowDecorations::Client);
        }
    }
    options
}

fn restore(saved: Option<WindowPlace>, cx: &App) -> WindowBounds {
    let Some(place) = saved else {
        return WindowBounds::centered(None, DEFAULT_SIZE, cx);
    };
    let width = if place.width.is_finite() && place.width >= MIN_SIDE {
        place.width
    } else {
        f32::from(DEFAULT_SIZE.width)
    };
    let height = if place.height.is_finite() && place.height >= MIN_SIDE {
        place.height
    } else {
        f32::from(DEFAULT_SIZE.height)
    };
    let wanted = Size {
        width: px(width),
        height: px(height),
    };
    let saved = Bounds::new(point(px(place.x), px(place.y)), wanted);
    let display = cx.displays().into_iter().find(|display| match &place.display {
        Some(id) => display.uuid().is_ok_and(|uuid| uuid.to_string() == *id),
        None => reachable(saved, display.visible_bounds()),
    });
    let bounds = match display {
        Some(display) if reachable(saved, display.visible_bounds()) => saved,
        // The same display may now be on the other side or at another scale.
        Some(display) => Bounds::centered(Some(display.id()), wanted, cx),
        None => Bounds::centered(None, wanted, cx),
    };
    if place.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

/// Leave enough of the title bar to drag. A sliver at the bottom is not enough.
fn reachable(saved: Bounds<Pixels>, screen: Bounds<Pixels>) -> bool {
    if !f32::from(saved.origin.x).is_finite() || !f32::from(saved.origin.y).is_finite() {
        return false;
    }
    let title = Bounds::new(
        saved.origin,
        Size {
            width: saved.size.width,
            height: px(48.0),
        },
    );
    let visible = title.intersect(&screen);
    visible.size.width >= px(160.0) && visible.size.height >= px(32.0)
}
