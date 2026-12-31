//! Search and category navigation. The rail becomes a scrolling strip in narrow windows.
use au_ui_kit::controls::{
    ButtonVariants as _, IconSized as _, Selectable as _, Sizable as _, field, icon, icon_button, navigation_button,
};
use au_ui_kit::{IconName, Tokens, t, type_size};
use gpui_kit::component::{Icon, button::Button, scroll::ScrollableElement as _};
use gpui_kit::{
    ClickEvent, Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, Styled as _, div, px, text,
};

use super::SettingsView;

pub(super) const SIDEBAR: f32 = 260.;

impl SettingsView {
    pub(super) fn navigation(&self, narrow: bool, filtering: bool, count: usize, cx: &mut Context<Self>) -> Div {
        let tokens = *Tokens::get(cx);
        // A quiet tint separates this second level of navigation from the app rail and the page.
        let ground = tokens
            .surface
            .blend(tokens.ink.opacity(0.035))
            .blend(tokens.accent.opacity(0.045));
        let edge = tokens.border;
        let inset = ground.blend(gpui_kit::black().opacity(if ground.l < 0.5 { 0.30 } else { 0.065 }));
        let pages = div().id("settings-pages").flex().gap_1().min_h_0();
        let mut pages = if narrow {
            // Leave the scrollbar its own strip below the 42 px category buttons.
            pages.w_full().h(px(60.)).pb(px(18.)).overflow_x_scrollbar()
        } else {
            pages.flex_col().flex_1().pr_2().overflow_y_scrollbar()
        };
        let changed_label = t!("settings.modified");
        let modified = Button::new("settings-modified")
            .key_context("AuButton")
            .ghost()
            .accessibility_label(t!("settings.modified-count", count = count.to_string()))
            .selected(self.modified)
            .aria_selected(self.modified)
            .h(px(42.))
            .flex_shrink_0()
            .justify_start()
            .rounded(px(10.))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_1()
                    .child(Icon::new(IconName::Filter).with_size(px(18.)))
                    .child(div().min_w_0().truncate().text_base().child(changed_label))
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_size(type_size(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .rounded(px(10.))
                            .px_2()
                            .bg(tokens.ink.opacity(0.07))
                            .text_color(tokens.ink)
                            .child(count.to_string()),
                    ),
            )
            .on_click(cx.listener(|view: &mut Self, _, _, cx| {
                view.modified = !view.modified;
                view.scroll.set_offset(Default::default());
                cx.notify();
            }));
        let modified = if narrow { modified } else { modified.w_full() };
        pages = pages.child(navigation_button(
            "settings-modified-highlight",
            modified,
            self.modified,
            &tokens,
        ));
        for (i, page) in self.pages.iter().enumerate() {
            if !narrow && (i == 0 || page.id == "shortcuts") {
                pages = pages.child(div().mx_2().my_2().h(px(1.)).flex_shrink_0().bg(edge));
            }
            let selected = !filtering && page.id == self.active;
            let fg = if selected {
                tokens.accent_soft_ink
            } else {
                tokens.ink_muted
            };
            let title = t!(page.title);
            let content = div()
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .px_1()
                .text_color(fg)
                .child(icon(page.icon).with_size(px(18.)))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_base()
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .child(title.clone()),
                );
            let page_id = page.id;
            let button = Button::new(format!("settings-page-{}", page.id))
                .key_context("AuButton")
                .ghost()
                .accessibility_label(title)
                .child(content)
                .selected(selected)
                .aria_selected(selected)
                .flex_shrink_0()
                .h(px(42.))
                .rounded(px(10.))
                .justify_start()
                .on_click(cx.listener(move |view: &mut Self, _: &ClickEvent, window, cx| {
                    if view.active != page_id || view.modified || !view.query.is_empty() {
                        view.reveal.advance();
                    }
                    view.active = page_id.to_owned();
                    view.scroll.set_offset(Default::default());
                    view.modified = false;
                    if !view.query.is_empty() {
                        view.query.clear();
                        view.search.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    cx.notify();
                }));
            let button = if narrow { button } else { button.w_full() };
            pages = pages.child(navigation_button(("settings-highlight", i), button, selected, &tokens));
        }
        let mut search = div()
            .id("settings-top")
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    field(&self.search, t!("settings.search-label"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .with_size(px(17.))
                                .text_color(tokens.ink_muted),
                        )
                        .id("settings-search")
                        .bg(inset)
                        .w_full()
                        .large()
                        .h(px(40.)),
                ),
            );
        if !self.query.is_empty() {
            search = search.child(
                icon_button("settings-search-clear", IconName::Close, t!("settings.clear-search"))
                    .sized(px(36.), px(18.))
                    .on_click(cx.listener(|view: &mut Self, _, window, cx| {
                        view.query.clear();
                        view.scroll.set_offset(Default::default());
                        view.search.update(cx, |state, cx| state.set_value("", window, cx));
                        cx.notify();
                    })),
            );
        }
        let sidebar = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .px(px(14.))
            .pb_3()
            .gap_3()
            .bg(ground);
        if narrow {
            sidebar.w_full().pt_3().pb_0().border_b_1().border_color(edge)
        } else {
            sidebar
                .w(px(SIDEBAR))
                .pt(px(28.))
                .border_r_1()
                .border_color(edge)
                .child(
                    div()
                        .px_2()
                        .pb_2()
                        .text_size(type_size(22.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text!(t!("shell.page-settings"))),
                )
        }
        .child(search)
        .child(pages)
    }
}
