use au_ui_kit::controls::{
    ButtonVariants as _, Disableable as _, button, dropdown, field, icon, icon_button, segmented, slider, switch_only,
};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AccessibleAction, AnyElement, BoxShadow, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, point,
    px, size, text,
};
use serde_json::json;

use super::{
    Action, BoxPx, Cluster,
    fields::{Control, Item, Number, Row},
};
use crate::{StageArea, area::at, editor, stage::Stage};

const ROW: f32 = 36.;
const PAD: f32 = 12.;

fn row_height(row: &Row) -> f32 {
    match row.control {
        Control::Colours(_) => 54.,
        Control::Menu(_) | Control::Icon(_) => 42.,
        _ => ROW,
    }
}

fn shadow(t: &Tokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: t.scrim.opacity(if t.background.l < 0.5 { 0.30 } else { 0.14 }),
        offset: point(px(0.), px(8.)),
        blur_radius: px(24.),
        spread_radius: px(0.),
        inset: false,
    }]
}

fn place(view: BoxPx, tiles: &[BoxPx], height: Pixels) -> Option<BoxPx> {
    let group = tiles.iter().copied().reduce(|a, b| a.union(&b))?;
    let gap = px(14.);
    let w = px(340.).min(view.size.width);
    let h = height.min((view.size.height - px(48.)).max(px(0.)));
    if w <= px(0.) || h <= px(0.) {
        return None;
    }
    let left = view.origin.x;
    let top = view.origin.y;
    let right = view.right() - w;
    let bottom = view.bottom() - h;
    let x = group.origin.x.max(left).min(right);
    let y = group.origin.y.max(top).min(bottom);
    let rect = |x, y| BoxPx {
        origin: point(x, y),
        size: size(w, h),
    };
    let mut sides = [
        (view.right() - group.right(), group.right() + gap),
        (group.origin.x - left, group.origin.x - gap - w),
    ];
    if sides[1].0 > sides[0].0 {
        sides.swap(0, 1);
    }
    for (room, start) in sides {
        if room >= w + gap {
            return Some(rect(start.max(left).min(right), y));
        }
    }
    let below = view.bottom() - group.bottom() - gap;
    let above = group.origin.y - top - gap;
    if below >= h && below >= above {
        return Some(rect(x, group.bottom() + gap));
    }
    if above >= h {
        return Some(rect(x, group.origin.y - gap - h));
    }
    // A selection can surround a clear space, for instance at opposite corners.
    if tiles.len() > 1 {
        let xs = [left, right]
            .into_iter()
            .chain(tiles.iter().flat_map(|b| [b.right() + gap, b.origin.x - gap - w]));
        for x in xs.filter(|x| *x >= left && *x <= right) {
            for y in [top, bottom].into_iter().chain(tiles.iter().map(|b| b.bottom() + gap)) {
                let card = rect(x, y);
                if y >= top && y <= bottom && tiles.iter().all(|b| !b.intersects(&card)) {
                    return Some(card);
                }
            }
        }
    }
    // A short scroll view still leaves the tile visible on a phone.
    if below.max(above) >= px(ROW + 2. * PAD) {
        let mut card = rect(x, if below >= above { group.bottom() + gap } else { top });
        card.size.height = below.max(above);
        return Some(card);
    }
    let centre = group.center();
    Some(rect(
        if centre.x < view.center().x { right } else { left },
        if centre.y < view.center().y { bottom } else { top },
    ))
}

impl Stage {
    pub(crate) fn draw_settings(
        &mut self,
        area: &StageArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let Some(mut s) = self.editor.settings.take() else {
            return Vec::new();
        };
        if !self.editor.loose || self.editor.selected != s.ids {
            return Vec::new();
        }
        // Expanding every playlist and preparing each dropdown belongs to a
        // change of the settings, not to each frame of a slider or animation.
        let tokens = *Tokens::get(cx);
        if s.row_tokens != Some(tokens) {
            let tiles = self.selection();
            let Some(first) = tiles.first() else { return Vec::new() };
            let fields = self.fields(&tiles);
            s.rows = s.build_rows(&tiles, &fields, &self.ui, cx);
            s.hidden_rows = if first.widget == "visualizer" {
                let widgets = self.ui.engine.slices().widgets.borrow().clone();
                super::info(&widgets, &first.widget).map_or(0, |i| i.settings.len().saturating_sub(fields.len()))
            } else {
                0
            };
            s.prepare(window, cx);
            s.row_tokens = Some(tokens);
        }
        let avoid = area
            .tiles
            .iter()
            .filter(|p| s.ids.contains(&p.id))
            .map(|p| p.bounds)
            .collect::<Vec<_>>();
        let view = self.editor.viewport;
        let content = px(2. * PAD + s.rows.iter().map(row_height).sum::<f32>());
        // Reserve the possible growth before positioning. Changing a style must not shift the controls.
        let hidden = s.hidden_rows;
        // The bar under the lobby stays free.
        let mut room = view;
        room.size.height = (editor::bar::bottom(view).origin.y - view.origin.y - px(8.)).max(px(0.));
        let Some(mut card) = place(room, &avoid, content + px(ROW * hidden as f32)) else {
            return Vec::new();
        };
        card.size.height = card.size.height.min(content);
        s.card = Some(card);
        let element = s.draw(card, view, window, cx);
        self.editor.settings = Some(s);
        vec![element]
    }
}

impl Cluster {
    fn draw(&self, card: BoxPx, view: BoxPx, window: &Window, cx: &mut Context<Stage>) -> AnyElement {
        let t = *Tokens::get(cx);
        let mut footer = None;
        let mut list = div()
            .id("tile-settings-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        for row in &self.rows {
            let mut line = div()
                .id(format!("tile-row-{}", row.id))
                .w_full()
                .h(px(row_height(row)))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.));
            if let Some(handle) = self.focus.get(&row.id) {
                line = line.track_focus(handle).tab_group();
                if handle.is_focused(window) {
                    line = line.rounded(px(8.)).bg(t.pressable(0.09));
                }
            }
            match &row.control {
                Control::Colours(_) => {
                    line = line
                        .flex_col()
                        .items_start()
                        .gap(px(2.))
                        .child(div().truncate().child(text!(row.label.clone())))
                        .children(self.control(row, cx));
                }
                Control::Head => {
                    line = line
                        .child(
                            div()
                                .truncate()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text!(row.label.clone())),
                        )
                        .child(
                            div().debug_selector(|| "tile-setting-close".into()).child(
                                icon_button("close-settings", IconName::CloseCircle, t!("tile_settings.close"))
                                    .on_click(
                                        cx.listener(|s, _, window, cx| s.finish_settings(true, true, window, cx)),
                                    ),
                            ),
                        );
                }
                Control::Heading => {
                    line = line
                        .debug_selector(|| "tile-setting-look".into())
                        .text_size(px(12.))
                        .text_color(t.ink_subtle)
                        .child(text!(row.label.clone()));
                }
                Control::Warning => {
                    line = line
                        .debug_selector(|| "tile-setting-warning".into())
                        .justify_start()
                        .text_color(t.ink_subtle)
                        .role(Role::Note)
                        .aria_label(row.label.clone())
                        .child(icon("danger-triangle").size(px(16.)))
                        .child(text!(row.label.clone()));
                }
                Control::Reset(enabled) => {
                    line = line.child(
                        div().debug_selector(|| "tile-setting-reset".into()).child(
                            button("reset-settings", row.label.clone())
                                .ghost()
                                .disabled(!enabled)
                                .on_click(cx.listener(|s, _, _, cx| s.change(Action::Reset, cx))),
                        ),
                    );
                    // Keep the last action within reach as the options above it grow.
                    // On very short cards let everything scroll together instead.
                    if card.size.height >= px(ROW * 4. + PAD * 2.) {
                        footer = Some(line);
                        continue;
                    }
                }
                _ => {
                    let label = if self.picture_error == Some(row.id.as_str()) {
                        t!("tile_settings.bad-emblem")
                    } else {
                        row.label.clone()
                    };
                    line = line
                        .child(div().flex_1().min_w_0().truncate().child(text!(label)))
                        .children(self.control(row, cx));
                }
            }
            list = list.child(line);
        }
        at(card, view)
            .id("tile-settings")
            .debug_selector(|| "tile-settings".into())
            .role(Role::Group)
            .aria_label(self.rows[0].label.clone())
            .occlude()
            .flex()
            .flex_col()
            .rounded(px(18.))
            .p(px(PAD))
            .bg(t.sheet_strong)
            .shadow(shadow(&t))
            .text_size(px(13.))
            .text_color(t.ink)
            .overflow_hidden()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(list)
            .children(footer)
            .into_any_element()
    }

    fn control(&self, row: &Row, cx: &mut Context<Stage>) -> Option<AnyElement> {
        let key = row.id.clone();
        let id = format!("tile-setting-{key}");
        let label = row.label.clone();
        let mut base = div()
            .id(format!("control-{key}"))
            .debug_selector(|| id.clone())
            .flex_shrink_0();
        let element = match &row.control {
            Control::Note(note) => base
                .role(Role::Note)
                .aria_label(format!("{label} {note}"))
                .text_color(Tokens::get(cx).ink_subtle)
                .child(text!(note.clone())),
            Control::Toggle(on) => base.child(switch_only(id, label, *on).on_change(cx.listener(
                move |s, value: &bool, _, cx| {
                    s.change(Action::Set(key.clone(), Some(json!(value))), cx);
                },
            ))),
            Control::Text { .. } => {
                let input = &self.inputs.get(&key)?.state;
                base.w(px(176.))
                    .child(field(input, label).id(id).w_full().h(px(30.)).text_size(px(13.)))
            }
            Control::Number(number) => return self.amount(row, *number, cx),
            Control::Segments(items) => {
                let selected = items.iter().position(|i| i.selected).unwrap_or(items.len());
                let actions = items.iter().map(|i| i.action.clone()).collect::<Vec<_>>();
                let stage = cx.weak_entity();
                base.child(
                    segmented(id, label, items.iter().map(|i| i.label.clone()), selected).on_choose(
                        move |index, _, cx| {
                            if let Some(action) = actions.get(index) {
                                let _ = stage.update(cx, |s, cx| s.change(action.clone(), cx));
                            }
                        },
                    ),
                )
            }
            Control::Menu(_) | Control::Icon(_) => {
                let menu = &self.menus.get(&key)?.state;
                let mut width = px(176.);
                if let Control::Icon(chosen) = &row.control
                    && let Some(name) = IconName::from_name(chosen)
                {
                    width -= px(24.);
                    base = base
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(icon(name.name()).size(px(18.)));
                }
                base.w(px(176.))
                    .h(px(40.))
                    .child(dropdown(id, menu, label, width, false, cx))
            }
            Control::Colours(items) => {
                base = base
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .role(Role::Group)
                    .aria_label(label);
                for (index, item) in items.iter().enumerate() {
                    base = base.child(swatch(&id, index, item, cx));
                }
                base
            }
            _ => return None,
        };
        Some(element.into_any_element())
    }

    fn amount(&self, row: &Row, number: Number, cx: &Context<Stage>) -> Option<AnyElement> {
        let state = &self.sliders.get(&row.id)?.state;
        let value = number.rounded(state.read(cx).value().end()).to_string();
        let value: SharedString = if number.percent {
            t!("tile_settings.percent", value = value)
        } else {
            value.into()
        };
        let spoken = format!("{} {value}", row.label);
        let id = format!("tile-setting-{}", row.id);
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .w(px(183.))
                .flex_shrink_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(|| id.clone())
                        .child(slider(state, spoken)),
                )
                .child(
                    div()
                        .w(px(48.))
                        .debug_selector(|| format!("{id}-value"))
                        .text_right()
                        .text_color(Tokens::get(cx).ink_muted)
                        .child(text!(value)),
                )
                .into_any_element(),
        )
    }
}

fn swatch(id: &str, index: usize, item: &Item, cx: &mut Context<Stage>) -> AnyElement {
    let t = *Tokens::get(cx);
    let name = item.label.clone();
    let action = item.action.clone();
    let stage = cx.weak_entity();
    let selector = format!("{id}-{index}");
    let mut dot = div()
        .size(px(22.))
        .rounded_full()
        .bg(item.colour.unwrap_or(t.pressable(0.12)));
    if item.colour.is_none() {
        dot = dot
            .flex()
            .items_center()
            .justify_center()
            .child(icon("undo-left").size(px(14.)));
    }
    if item.selected {
        dot = dot.border_2().border_color(t.ink);
    }
    let click = item.action.clone();
    div()
        .debug_selector(|| selector.clone())
        .id(selector)
        .size(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .role(Role::Button)
        .aria_label(name.clone())
        .aria_toggled(item.selected.into())
        .cursor_pointer()
        .tooltip(move |window, cx| Tooltip::new(name.clone()).build(window, cx))
        .on_click(cx.listener(move |s, _, _, cx| s.change(click.clone(), cx)))
        .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
            let _ = stage.update(cx, |s, cx| s.change(action.clone(), cx));
        })
        .child(dot)
        .into_any_element()
}
