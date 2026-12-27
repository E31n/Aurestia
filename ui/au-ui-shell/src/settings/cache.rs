//! One-shot playback cache cleanup, independent of the cache limit.

use au_contracts::engine::{DownloadIntent, Intent};
use au_contracts::nav::Route;
use au_ui_kit::controls::button;
use au_ui_kit::{UiCx, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{AnyView, App, AppContext as _, Context, IntoElement, Render, Window};

pub(super) fn clear(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| ClearCache { ui }).into()
}

struct ClearCache {
    ui: UiCx,
}

impl Render for ClearCache {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let engine = self.ui.engine.clone();
        button("settings-clear-playback-cache", t!("settings.storage.clear-action")).on_click(move |_, window, cx| {
            let engine = engine.clone();
            window.open_alert_dialog(cx, move |alert, _, _| {
                let engine = engine.clone();
                alert
                    .title(t!("settings.storage.clear-title"))
                    .description(t!("settings.storage.clear-confirm"))
                    .confirm()
                    .ok_text(t!("settings.storage.clear-action"))
                    .cancel_text(t!("settings.storage.clear-cancel"))
                    .on_ok(move |_, _, _| {
                        engine.dispatch(Intent::Download(DownloadIntent::ClearPlaybackCache));
                        true
                    })
            });
        })
    }
}
