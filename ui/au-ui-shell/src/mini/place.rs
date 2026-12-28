use au_contracts::engine::{EngineApi, Intent, SettingKey, SettingsIntent};
use au_ui_kit::UiCx;
use gpui_kit::{App, Bounds, Pixels, Point, Size, WindowBounds, WindowKind, WindowOptions, point, px, size};
use serde_json::json;

use super::Style;

pub(super) const ART_SIDE: f32 = 292.0;

pub(super) fn dimensions(style: Style) -> Size<Pixels> {
    if style == Style::Artwork {
        size(px(ART_SIDE), px(ART_SIDE))
    } else if style == Style::Tiny {
        size(px(240.0), px(56.0))
    } else {
        size(px(320.0), px(96.0))
    }
}

pub fn options(ui: &UiCx, tiny: bool, cx: &App) -> WindowOptions {
    for_style(ui, Style::bar(tiny), cx)
}

pub(super) fn for_style(ui: &UiCx, style: Style, cx: &App) -> WindowOptions {
    let size = dimensions(style);
    let saved = ui.engine.slices().settings.borrow().ui::<[f32; 2]>("mini");
    let bounds = saved
        .map(|[x, y]| Bounds::new(point(px(x), px(y)), size))
        .filter(|bounds| {
            cx.displays()
                .iter()
                .any(|display| bounds.is_contained_within(&display.visible_bounds()))
        })
        .unwrap_or_else(|| Bounds::centered(None, size, cx));
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        kind: WindowKind::PopUp,
        // Allow the desktop to show through the four corner cutouts.
        window_background: gpui_kit::WindowBackgroundAppearance::Transparent,
        titlebar: None,
        app_owns_titlebar_drag: true,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    }
}

pub fn remember(engine: &dyn EngineApi, origin: Point<Pixels>) {
    let coordinates = [f32::from(origin.x), f32::from(origin.y)];
    if coordinates.into_iter().all(f32::is_finite) {
        engine.dispatch(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::Ui("mini".into()),
            value: json!(coordinates),
        }));
    }
}
