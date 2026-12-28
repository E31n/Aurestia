//! One-shot playback cache cleanup, independent of the cache limit.

use au_contracts::nav::Route;
use au_ui_kit::UiCx;
use au_ui_kit::controls::clear_playback_cache_button;
use gpui_kit::{AnyView, App, AppContext as _, Context, IntoElement, Render, Window};

pub(super) fn clear(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| ClearCache { ui }).into()
}

struct ClearCache {
    ui: UiCx,
}

impl Render for ClearCache {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        clear_playback_cache_button("settings-clear-playback-cache", &self.ui)
    }
}
