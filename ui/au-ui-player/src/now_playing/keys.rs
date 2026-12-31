//! Keys of the Now Playing page: L toggles lyrics, Q toggles queue, Escape closes a panel, B adds a bookmark.

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AnyWindowHandle, App, Keystroke, WeakEntity, Window};

use super::NowPlaying;
use super::layout::Panel;

pub(super) fn handle(
    view: &WeakEntity<NowPlaying>,
    stroke: &Keystroke,
    window_handle: AnyWindowHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if window.window_handle() != window_handle
        || window.has_focused_input(cx)
        || window.has_active_dialog(cx)
        || window.has_active_sheet(cx)
    {
        return;
    }
    if stroke.modifiers.modified()
        || view.upgrade().is_none_or(|view| {
            let player = view.read(cx);
            player.ui.nav.current(cx).kind != au_contracts::nav::RouteKind::Player
                || player.slots.visualizer_handles_key(&stroke.key, window, cx)
        })
    {
        return;
    }
    match stroke.key.as_str() {
        "1" => {
            let _ = view.update(cx, |view, cx| view.set_panel(Panel::None, cx));
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        "2" => {
            let _ = view.update(cx, |view, cx| view.set_panel(Panel::Lyrics, cx));
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        "3" => {
            let _ = view.update(cx, |view, cx| view.set_panel(Panel::Queue, cx));
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        "escape" => {
            let closed = view
                .update(cx, |view, cx| {
                    if view.audio_open {
                        view.toggle_audio(cx);
                        return true;
                    }
                    if view.cancel_trim(cx) {
                        return true;
                    }
                    if view.config.panel != Panel::None {
                        view.set_panel(Panel::None, cx);
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if closed {
                window.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        _ => {}
    }

    let letter = stroke.key_char.as_deref().unwrap_or(stroke.key.as_str());
    if letter.eq_ignore_ascii_case("l") {
        let _ = view.update(cx, |view, cx| view.toggle_panel(Panel::Lyrics, cx));
        window.prevent_default();
        cx.stop_propagation();
    } else if letter.eq_ignore_ascii_case("q") {
        let _ = view.update(cx, |view, cx| view.toggle_panel(Panel::Queue, cx));
        window.prevent_default();
        cx.stop_propagation();
    } else if letter.eq_ignore_ascii_case("b") {
        let added = view.update(cx, |view, cx| view.add_bookmark(cx)).unwrap_or(false);
        if added {
            window.prevent_default();
            cx.stop_propagation();
        }
    }
}
