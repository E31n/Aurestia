//! Now Playing shortcuts. Number keys switch between the player and its panels.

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
        || window.default_prevented()
        || window.has_focused_input(cx)
        || window.has_active_dialog(cx)
        || window.has_active_sheet(cx)
    {
        return;
    }
    use au_ui_kit::player_keys::{self, Action};
    let Some(player) = view.upgrade() else { return };
    let state = player.read(cx);
    if state.ui.nav.current(cx).kind != au_contracts::nav::RouteKind::Player {
        return;
    }
    let action = player_keys::action(&state.ui, stroke, cx);
    if state.slots.visualizer_handles_key(&stroke.key, window, cx)
        && !matches!(
            action,
            Some(
                Action::Main
                    | Action::Lyrics
                    | Action::Queue
                    | Action::Visualizer
                    | Action::ToggleLyrics
                    | Action::ToggleQueue
                    | Action::ToggleVisualizer
            )
        )
    {
        return;
    }
    let handled = player.update(cx, |view, cx| {
        if stroke.key == "escape" && !stroke.modifiers.modified() {
            if view.audio_open {
                view.toggle_audio(cx);
            } else if view.cancel_trim(cx) {
                return true;
            } else if view.config.panel != Panel::None {
                view.set_panel(Panel::None, cx);
            } else {
                return false;
            }
            return true;
        }
        match action {
            Some(Action::Main) => view.set_panel(Panel::None, cx),
            Some(Action::Lyrics) => view.set_panel(Panel::Lyrics, cx),
            Some(Action::Queue) => view.set_panel(Panel::Queue, cx),
            Some(Action::Visualizer) => view.set_panel(Panel::Visualizer, cx),
            Some(Action::ToggleLyrics) => view.toggle_panel(Panel::Lyrics, cx),
            Some(Action::ToggleQueue) => view.toggle_panel(Panel::Queue, cx),
            Some(Action::ToggleVisualizer) => view.toggle_panel(Panel::Visualizer, cx),
            Some(Action::Bookmark) => return view.add_bookmark(cx),
            _ => return false,
        }
        true
    });
    if handled {
        window.prevent_default();
        cx.stop_propagation();
    }
}
