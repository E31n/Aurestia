//! A single scrolling column. Sentence fragments wrap together on small screens.
use au_contracts::engine::{RuleField as F, RuleOp as Op};
use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, IconName, Sizable as _, button, field, icon_button, switch,
};
use au_ui_kit::{Tokens, t};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled, TestSupportExt as _, Window, div, px, text,
};

use super::choices::{fields, sorts};
use super::rules::{MAX_RULES, Row, Template};
use super::{Editor, Part};

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let narrow = window.viewport_size().width < px(560.);
        let mut page = v_flex()
            .w_full()
            .max_w(px(860.))
            .flex_shrink_0()
            .items_start()
            .gap_4()
            .child(self.header(narrow, window, cx));
        if self.memory.borrow().original.is_none() {
            let mut templates = h_flex().w_full().flex_wrap().gap_2();
            for (id, label, template) in [
                ("smart-gems", t!("smart.gems"), Template::Gems),
                ("smart-fresh", t!("smart.fresh"), Template::Fresh),
                ("smart-stars", t!("smart.stars"), Template::Stars),
            ] {
                templates = templates.child(button(id, label.clone()).small().on_click(cx.listener(
                    move |view, _: &ClickEvent, window, cx| view.apply(template, label.clone(), window, cx),
                )));
            }
            page = page.child(templates);
        }
        page = page.child(
            h_flex()
                .gap_2()
                .items_center()
                .flex_wrap()
                .child(text!(t!("smart.match")))
                .child(self.menu(
                    "smart-match",
                    self.draft.all,
                    vec![(true, t!("smart.all")), (false, t!("smart.any"))],
                    |draft, all| draft.all = all,
                    cx,
                ))
                .child(text!(t!("smart.these"))),
        );
        let mut lines = v_flex().w_full().gap_2().items_start();
        for i in 0..self.draft.rows.len() {
            lines = lines.child(self.sentence(i, window, cx));
        }
        page = page.child(
            lines.child(
                button("smart-add", t!("smart.add"))
                    .ghost()
                    .icon(IconName::Add)
                    .disabled(self.draft.rows.len() >= MAX_RULES)
                    .on_click(cx.listener(|view, _: &ClickEvent, _, cx| {
                        if view.draft.rows.len() < MAX_RULES {
                            view.draft.rows.push(Row::new(F::Genre));
                            view.changed(cx);
                        }
                    })),
            ),
        );
        if let Some(info) = self.note() {
            page = page.child(div().text_size(px(13.)).text_color(tokens.ink_muted).child(text!(info)));
        }
        page = page.child(self.order(window, cx)).child(self.results(&tokens, cx));
        v_flex()
            .id("smart-editor")
            .test_support()
            .size_full()
            .items_center()
            .track_focus(&self.focus)
            .overflow_y_scroll()
            .track_scroll(&self.memory.borrow().scroll)
            .bg(tokens.background)
            .text_color(tokens.ink)
            .text_size(px(14.))
            .p(if narrow { px(16.) } else { px(24.) })
            .child(page)
    }
}

impl Editor {
    fn reason(&self) -> Option<SharedString> {
        if self.draft.name.trim().is_empty() {
            Some(t!("smart.need-name"))
        } else if self.draft.rows.is_empty() {
            Some(t!("smart.need-rule"))
        } else if self.draft.rows.iter().any(|r| r.rule().is_none()) || self.draft.rows.len() > MAX_RULES {
            Some(t!("smart.incomplete"))
        } else if self.draft.rules().is_none() {
            Some(t!("smart.bad-limit"))
        } else {
            None
        }
    }

    fn header(&mut self, narrow: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let name = self.input(Part::Name, t!("smart.new"), window, cx);
        let name = field(&name, t!("smart.name"))
            .id("smart-name")
            .large()
            .w_full()
            .h(px(48.))
            .text_size(if narrow { px(22.) } else { px(26.) })
            .line_height(px(36.))
            .font_weight(FontWeight::SEMIBOLD);
        let mut save = button("smart-save", t!("smart.save"))
            .primary()
            .on_click(cx.listener(|view, _: &ClickEvent, _, cx| view.save(cx)));
        if let Some(why) = self.reason() {
            save = save.disabled(true).tooltip(why);
        }
        let actions = h_flex()
            .gap_2()
            .flex_shrink_0()
            .justify_end()
            .child(
                button("smart-cancel", t!("smart.cancel"))
                    .ghost()
                    .on_click(cx.listener(|view, _: &ClickEvent, window, cx| view.cancel(window, cx))),
            )
            .child(save);
        if narrow {
            v_flex().w_full().gap_2().child(name).child(actions.w_full())
        } else {
            h_flex()
                .w_full()
                .gap_4()
                .items_center()
                .child(div().min_w_0().flex_1().child(name))
                .child(actions)
        }
    }

    fn sentence(&mut self, i: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let row = self.draft.rows[i].clone();
        let mut parts = h_flex()
            .flex_wrap()
            .min_w_0()
            .items_center()
            .gap_1()
            .child(self.menu(
                ("smart-field", i),
                row.field,
                fields(),
                move |draft, field| {
                    if draft.rows[i].field != field {
                        draft.rows[i] = Row::new(field);
                    }
                },
                cx,
            ))
            .child(self.operator(i, &row, cx));
        if !matches!(row.field, F::Liked | F::Lossless) {
            let mut values = h_flex()
                .items_center()
                .gap_1()
                .child(self.value(i, &row, false, window, cx));
            if row.op == Op::Between {
                values = values
                    .child(text!(t!("smart.and")))
                    .child(self.value(i, &row, true, window, cx));
            }
            if row.op == Op::WithinDays {
                values = values.child(text!(t!(
                    "smart.days",
                    count = row.first.parse::<u32>().unwrap_or_default()
                )));
            }
            parts = parts.child(values);
        }
        h_flex().w_full().items_center().gap_1().child(parts).child(
            icon_button(("smart-remove", i), IconName::Close, t!("smart.remove", number = i + 1)).on_click(
                cx.listener(move |view, _: &ClickEvent, window, cx| {
                    if window.last_input_was_keyboard() {
                        window.focus_next(cx);
                    }
                    view.draft.rows.remove(i);
                    view.changed(cx);
                }),
            ),
        )
    }

    fn value(&mut self, i: usize, row: &Row, upper: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let id = (if upper { "smart-upper" } else { "smart-value" }, i);
        if let Some(mut choices) = self.values(row.field) {
            let selected = if upper { &row.second } else { &row.first };
            if !selected.is_empty() && !choices.iter().any(|(value, _)| value == selected) {
                let label = if matches!(row.field, F::Source | F::InPlaylist) {
                    t!("smart.missing")
                } else {
                    selected.clone().into()
                };
                choices.push((selected.clone(), label));
            }
            return self.menu(
                id,
                selected.clone(),
                choices,
                move |draft, value| {
                    let row = &mut draft.rows[i];
                    if upper {
                        row.second = value;
                    } else {
                        row.first = value;
                    }
                },
                cx,
            );
        }
        let label = if upper { t!("smart.upper") } else { t!("smart.value") };
        let hint = if row.field == F::DurationMs {
            t!("smart.duration-hint")
        } else {
            label.clone()
        };
        let input = self.input(Part::Value(i, upper), hint, window, cx);
        let width = match row.field {
            F::Genre | F::Album | F::Title | F::Artist | F::AlbumArtist => 156.,
            F::DurationMs => 96.,
            _ => 76.,
        };
        field(&input, label).id(id).small().w(px(width)).into_any_element()
    }

    fn order(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let sort = h_flex()
            .items_center()
            .gap_2()
            .flex_wrap()
            .child(text!(t!("smart.sort")))
            .child(self.menu(
                "smart-sort",
                self.draft.sort,
                sorts(),
                |draft, sort| draft.sort = sort,
                cx,
            ));
        let mut limit = h_flex().items_center().gap_2().child(
            switch("smart-capped", t!("smart.at-most"), self.draft.limit.is_some()).on_change(cx.listener(
                |view, on: &bool, _, cx| {
                    view.draft.limit = on.then(|| "100".to_owned());
                    view.changed(cx);
                },
            )),
        );
        if let Some(value) = &self.draft.limit {
            let count = value.parse::<u32>().unwrap_or_default();
            let input = self.input(Part::Limit, "100".into(), window, cx);
            limit = limit
                .child(field(&input, t!("smart.limit")).id("smart-limit").small().w(px(76.)))
                .child(text!(t!("smart.songs", count = count)));
        } else {
            let muted = Tokens::get(cx).ink_muted;
            limit = limit.child(div().text_color(muted).child(text!(t!("kit.songs", count = 100))));
        }
        h_flex()
            .w_full()
            .items_center()
            .flex_wrap()
            .gap_4()
            .child(sort)
            .child(limit)
    }
}
