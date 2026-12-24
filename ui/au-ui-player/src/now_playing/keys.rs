//! Keys of the Now Playing page: 1 to 5 choose the layout, B puts a bookmark at the shown time.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AnyWindowHandle, App, Keystroke, WeakEntity, Window};

use super::NowPlaying;
use super::layout::Layout;

pub(super) fn handle(
    view: &WeakEntity<NowPlaying>,
    stroke: &Keystroke,
    window_handle: AnyWindowHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if window.window_handle() != window_handle || window.has_focused_input(cx) {
        return;
    }
    let layout = match stroke.key.as_str() {
        "1" => Some(Layout::Focus),
        "2" => Some(Layout::Lyrics),
        "3" => Some(Layout::Queue),
        "4" => Some(Layout::Stage),
        "5" => Some(Layout::Poster),
        _ => None,
    };
    if let Some(layout) = layout
        && !stroke.modifiers.modified()
    {
        let _ = view.update(cx, |view, cx| view.set_layout(layout, cx));
        window.prevent_default();
        cx.stop_propagation();
        return;
    }
    let letter = stroke.key_char.as_deref().unwrap_or(stroke.key.as_str());
    let bookmark = letter.eq_ignore_ascii_case("b")
        && !stroke.modifiers.control
        && !stroke.modifiers.alt
        && !stroke.modifiers.platform;
    if bookmark {
        let added = view
            .update(cx, |view, cx| view.add_bookmark(cx))
            .unwrap_or(false);
        if added {
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}
