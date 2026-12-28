//! The About page: version and the generated licence list.

use au_contracts::nav::Route;
use au_ui_kit::controls::{Sizable as _, button};
use au_ui_kit::{IconName, Tokens, UiCx, follow, t, type_size};
use gpui_kit::component::{Icon, link::Link};
use gpui_kit::{
    AnyView, App, AppContext as _, ClipboardItem, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, div, px, text,
};

/// Replaced by the release build with every licence of the lock file and every `NOTICE.md`.
const LICENCES: &str = include_str!("licences.txt");

pub(super) fn version(_: Route, ui: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        super::updates::watch_settings(&ui, cx);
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
        let platform = format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH);
        let identity = format!("Aurestia {value} ({platform})");
        let heading = div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(60.))
                    .rounded(px(16.))
                    .bg(tokens.accent_soft_fill())
                    .child(
                        Icon::new(IconName::AurestiaStar)
                            .with_size(px(38.))
                            .text_color(tokens.accent_soft_ink),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(type_size(23.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink)
                            .child(text!("Aurestia")),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1()
                            .child(text!(t!("settings.about.version-label")))
                            .child(text!(value))
                            .child(div().pl_2().child(text!(platform))),
                    ),
            );
        let creator = div()
            .flex()
            .items_center()
            .gap_1()
            .child(text!(t!("settings.about.creator")))
            .child(
                Link::new("about-creator")
                    .href("https://github.com/Thunder-Blaze")
                    .child(text!("Thunder-Blaze")),
            );
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button("about-copy", t!("settings.about.copy"))
                    .icon(IconName::ClipboardCopy)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(identity.clone()))),
            )
            .child(
                button("about-source", t!("settings.about.source"))
                    .icon(IconName::SquareTopUp)
                    .on_click(|_, _, cx| cx.open_url("https://github.com/E31n/Aurestia")),
            )
            .child(
                button("about-issue", t!("settings.about.issue"))
                    .icon(IconName::SquareTopUp)
                    .on_click(|_, _, cx| cx.open_url("https://github.com/E31n/Aurestia/issues/new")),
            )
            .child(
                button("about-support", t!("settings.about.support"))
                    .icon(IconName::Heart)
                    .on_click(|_, _, cx| cx.open_url("https://ko-fi.com/thunderblaze")),
            );
        div()
            .id("about-version")
            .flex()
            .flex_col()
            .gap_4()
            .min_w_0()
            .w_full()
            .text_base()
            .text_color(tokens.ink_muted)
            .child(heading)
            .child(creator)
            .child(actions)
            .children(super::updates::panel(&self.ui, cx))
    }
}

pub(super) fn licences(_: Route, _: UiCx, _: &mut Window, cx: &mut App) -> AnyView {
    cx.new(|_| LicencesView).into()
}

struct LicencesView;

impl Render for LicencesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let mut block = div().flex().flex_col().gap_1().min_w_0().w_full();
        let mut paragraph = false;
        for (index, line) in LICENCES.lines().map(str::trim_end).enumerate() {
            if line.is_empty() {
                paragraph = index > 0;
                continue;
            }
            let label = text!(id = ("settings-licences-line", index), line);
            let url = line
                .split_whitespace()
                .map(|word| word.trim_matches(['(', ')', '<', '>', '[', ']', ',', '.']))
                .find(|word| word.starts_with("https://") || word.starts_with("http://"));
            let content = match url {
                Some(url) => Link::new(("licence-link", index))
                    .href(url)
                    .child(label)
                    .into_any_element(),
                None => label.into_any_element(),
            };
            block = block.child(
                div()
                    .pt(px(if paragraph { 10. } else { 0. }))
                    .text_size(type_size(13.))
                    .line_height(type_size(20.))
                    .text_color(tokens.ink_muted)
                    .child(content),
            );
            paragraph = false;
        }
        block
    }
}
