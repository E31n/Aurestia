//! A field and one virtual list, with a quiet heading per group.

use std::ops::Range;

use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, field};
use au_ui_kit::{Registry, Tokens, t};
use gpui_kit::component::Icon;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, ClickEvent, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Styled as _, Window, div, px, text, uniform_list,
};

use super::Palette;
use super::results::{Action, Group, Item, Row};

const HEIGHT: f32 = 44.0;

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let input = field(&self.input, t!("palette.title"))
            .id("palette-input")
            .quiet()
            .w_full();
        let mut content = div()
            .id("palette-sheet")
            .flex()
            .flex_col()
            .w_full()
            .gap_2()
            .text_color(tokens.ink)
            .child(input);
        if !self.rows.is_empty() {
            let available = (f32::from(window.viewport_size().height) - 160.0).max(HEIGHT);
            let height = available.min(HEIGHT * self.rows.len().min(9) as f32);
            let list = uniform_list(
                "palette-results",
                self.rows.len(),
                cx.processor(|view, range: Range<usize>, _, cx| view.render_rows(range, cx)),
            )
            .track_scroll(&self.scroll)
            .w_full()
            .h(px(height));
            content = content.child(list);
        }
        let status = if self.failed {
            Some(t!("palette.failed"))
        } else if self.rows.is_empty() {
            Some(if self.pending.is_some() {
                t!("palette.loading")
            } else {
                t!("palette.empty")
            })
        } else {
            None
        };
        if let Some(status) = status {
            let color = if self.failed { tokens.danger } else { tokens.ink_muted };
            content = content.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(12.0))
                    .text_color(color)
                    .child(text!(id = "palette-status", status)),
            );
        }
        content
    }
}

impl Palette {
    fn render_rows(&self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let tokens = *Tokens::get(cx);
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?;
                Some(match row {
                    Row::Heading(group) => {
                        let title = group.title();
                        div()
                            .h(px(HEIGHT))
                            .flex()
                            .items_center()
                            .px_3()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(tokens.ink_muted)
                            .child(text!(id = ("palette-group", index), title))
                            .into_any_element()
                    }
                    Row::Choice(group, item) => self.choice(index, *group, item, cx),
                })
            })
            .collect()
    }

    fn choice(&self, index: usize, group: Group, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let tokens = *Tokens::get(cx);
        let selected = self.selected == Some(index);
        let color = if selected {
            tokens.accent_soft_ink
        } else {
            tokens.ink_muted
        };
        let mut content = div()
            .flex()
            .items_center()
            .w_full()
            .gap_3()
            .px_1()
            .child(Icon::new(group.icon()).with_size(px(16.0)).text_color(color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.0))
                    .text_color(if selected { color } else { tokens.ink })
                    .child(text!(id = ("palette-title", index), item.title.clone())),
            );
        let mut label = item.title.clone();
        if let Action::Command(id) = item.action {
            let keys = self.bindings.label(id, Registry::get(cx));
            if !keys.is_empty() {
                label = t!(
                    "palette.with-keys",
                    command = item.title.to_string(),
                    keys = keys.clone()
                );
                content = content.child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(12.0))
                        .text_color(color)
                        .child(text!(id = ("palette-keys", index), keys)),
                );
            }
        }
        let mut button = Button::new(("palette-choice", index))
            .ghost()
            .accessibility_label(label)
            .aria_selected(selected)
            .h(px(HEIGHT))
            .flex_1()
            .min_w_0()
            .rounded(px(8.0))
            .child(content)
            .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| view.choose(index, window, cx)));
        if selected {
            button = button.bg(tokens.accent_soft_fill());
        }
        div()
            .flex()
            .items_center()
            .gap_1()
            .w_full()
            .h(px(HEIGHT))
            .child(button)
            .into_any_element()
    }
}
