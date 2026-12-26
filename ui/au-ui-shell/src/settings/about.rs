//! The About page: version and the generated licence list.

use au_contracts::nav::Route;
use au_ui_kit::{Tokens, UiCx, follow, t};
use gpui_kit::{
    AnyView, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px, text,
};

/// Replaced by the release build with every licence of the lock file and every `NOTICE.md`.
const LICENCES: &str = include_str!("licences.txt");

pub(super) fn version(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        follow(&ui.engine.slices().system, cx, |_: &mut VersionView, _, cx| cx.notify());
        VersionView { ui }
    })
    .into()
}

struct VersionView {
    ui: UiCx,
}

impl Render for VersionView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let version = self.ui.engine.slices().system.borrow().version.clone();
        let value = if version.is_empty() {
            t!("settings.about.version-unknown")
        } else {
            gpui_kit::SharedString::from(version)
        };
        div()
            .id("about-version")
            .text_size(px(14.0))
            .text_color(tokens.ink_muted)
            .child(text!(value))
    }
}

pub(super) fn licences(_: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| LicencesView).into()
}

struct LicencesView;

impl Render for LicencesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let mut block = div().flex().flex_col().gap_2().min_w_0().w_full();
        for (index, line) in LICENCES
            .lines()
            .map(str::trim_end)
            .filter(|line| !line.is_empty())
            .enumerate()
        {
            block = block.child(
                div()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .text_color(tokens.ink_muted)
                    .child(text!(id = ("settings-licences-line", index), line)),
            );
        }
        block
    }
}
