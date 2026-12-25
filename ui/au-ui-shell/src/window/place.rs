//! Where the window goes and how big it is. Kept under the open `ui.window` setting.

use std::rc::Rc;

use au_ui_kit::{UiCx, t};
use gpui_kit::{
    App, Bounds, Pixels, PlatformDisplay, Point, Size, TitlebarOptions, Window, WindowBounds, WindowOptions, point, px,
};
use serde::{Deserialize, Serialize};

use super::frame::Zoomed;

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
        let zoom = cx.try_global::<Zoomed>().map_or(1.0, |zoomed| zoomed.0);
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
    let bounds = if place.x.is_finite() && place.y.is_finite() {
        let origin = point(px(place.x), px(place.y));
        if display_present(&place, origin, wanted, cx) {
            Bounds::new(origin, wanted)
        } else {
            // The monitor is gone: open in the middle of the main one.
            Bounds::centered(None, wanted, cx)
        }
    } else {
        Bounds::centered(None, wanted, cx)
    };
    if place.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

fn display_present(place: &WindowPlace, origin: Point<Pixels>, size: Size<Pixels>, cx: &App) -> bool {
    match place.display.as_deref() {
        Some(wanted) => cx
            .displays()
            .into_iter()
            .any(|display| display.uuid().ok().is_some_and(|id| id.to_string() == wanted)),
        None => {
            let (left, top) = (f32::from(origin.x), f32::from(origin.y));
            let (right, bottom) = (left + f32::from(size.width), top + f32::from(size.height));
            cx.displays().into_iter().any(|display| {
                let visible = display.visible_bounds();
                let (d_left, d_top) = (f32::from(visible.origin.x), f32::from(visible.origin.y));
                let (d_right, d_bottom) = (
                    d_left + f32::from(visible.size.width),
                    d_top + f32::from(visible.size.height),
                );
                left < d_right && right > d_left && top < d_bottom && bottom > d_top
            })
        }
    }
}
