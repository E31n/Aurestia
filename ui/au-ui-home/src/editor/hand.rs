//! Only the visible cards have live instances. A card taken out of the fan keeps its subscription.
use au_contracts::engine::{Intent, WidgetIntent, WidgetsSlice};
use au_contracts::home::{EditOp, Layout, LayoutKind, Rect, Size, Tile};
use au_contracts::widget::{WidgetFrame, WidgetInfo};
use au_home::edit::place_free;
use au_ui_kit::{
    Tokens, UiCx,
    motion::{Preset, spring},
    t,
};
use gpui_kit::{
    AccessibleAction, Context, Div, InteractiveElement as _, Keystroke, ParentElement as _, Pixels, Role,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, point, px, size, text,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

use super::{
    At, BoxPx, Editor,
    drag::Source,
    info, layout,
    room::{canvas, nearest},
};
use crate::{StageArea, area::at, blocks, stage::Stage};

struct Mini {
    frame: Arc<WidgetFrame>,
    tree: blocks::BlockTree,
    size: Size,
    _watch: Task<()>,
}

#[derive(Default)]
pub(super) struct Hand {
    pub raised: bool,
    filter: String,
    index: usize,
    visible: Vec<(String, BoxPx)>,
    live: HashMap<String, Mini>,
}

pub(super) fn default_rect(i: &WidgetInfo, kind: LayoutKind) -> Rect {
    let (w, h) = canvas(kind);
    Rect {
        x: 0.,
        y: 0.,
        w: i.default.w.clamp(6., w),
        h: i.default.h.clamp(5., h),
    }
}

pub(super) fn unique_id(layout: &Layout, widget: &str) -> String {
    let mut n = 1;
    while layout.tiles.iter().any(|t| t.id == format!("{widget}-{n}")) {
        n += 1;
    }
    format!("{widget}-{n}")
}

pub(super) fn free(layout: &Layout, kind: LayoutKind, r: Rect) -> Rect {
    let p = place_free(layout, Size { w: r.w, h: r.h });
    let (w, h) = canvas(kind);
    let wanted = Rect {
        x: p.x.min(w - r.w),
        y: p.y.min(h - r.h),
        ..r
    };
    let occupied: Vec<_> = layout.tiles.iter().map(|t| t.rect).collect();
    nearest(kind, wanted, &occupied).unwrap_or(wanted)
}

impl Stage {
    pub(crate) fn editor_scroll(&mut self, pos: At, delta: Pixels, control: bool, cx: &mut Context<Self>) {
        if control && let Some(area) = &self.area {
            super::zoom_out(area);
        } else if self.editor.hand.at(pos).is_some() && delta != px(0.) {
            let widgets = self.ui.engine.slices().widgets.borrow().clone();
            self.editor.hand.walk(&widgets, delta < px(0.));
            cx.notify();
        } else {
            self.scale_hero(pos, delta, cx);
        }
    }

    pub(super) fn add(&mut self, area: &StageArea, widget: &str, rect: Option<Rect>, cx: &mut Context<Self>) {
        let slices = self.ui.engine.slices();
        let home = slices.home.borrow().clone();
        let widgets = slices.widgets.borrow().clone();
        let Some(i) = info(&widgets, widget) else { return };
        let layout = layout(&home.doc, area.kind);
        let tile = Tile {
            id: unique_id(layout, widget),
            widget: widget.into(),
            rect: rect.unwrap_or_else(|| free(layout, area.kind, default_rect(i, area.kind))),
            pin: None,
            style: Default::default(),
            config: json!({}),
            actions: Default::default(),
            hidden: false,
            locked: false,
        };
        self.editor.art.chosen = false;
        self.editor.selected = vec![tile.id.clone()];
        self.edit(
            area.kind,
            EditOp::AddTile {
                layout: area.kind,
                tile,
            },
            t!("editor.added", name = i.name.as_str()),
            cx,
        );
    }
}

impl Hand {
    fn choices<'a>(&self, widgets: &'a WidgetsSlice) -> Vec<&'a WidgetInfo> {
        let query = self.filter.to_lowercase();
        widgets
            .installed
            .iter()
            .filter(|i| i.name.to_lowercase().contains(&query))
            .collect()
    }

    pub fn current<'a>(&self, widgets: &'a WidgetsSlice) -> Option<&'a WidgetInfo> {
        self.choices(widgets).get(self.index).copied()
    }

    pub fn lower(&mut self) {
        self.raised = false;
        self.filter.clear();
        self.index = 0;
    }

    pub fn clear(&mut self, ui: &UiCx) {
        self.visible.clear();
        self.trim(ui);
        self.lower();
    }

    fn trim(&mut self, ui: &UiCx) {
        self.live.retain(|id, _| {
            let keep = self.visible.iter().any(|(widget, _)| widget == id);
            if !keep {
                ui.engine.dispatch(Intent::Widget(WidgetIntent::Unmount {
                    instance: format!("hand:{id}"),
                }));
            }
            keep
        });
    }

    pub fn at(&self, pos: At) -> Option<&str> {
        self.visible
            .iter()
            .rev()
            .find(|(_, r)| r.contains(&pos))
            .map(|(s, _)| s.as_str())
    }

    pub fn zones(&self) -> Vec<BoxPx> {
        self.visible.iter().map(|(_, b)| *b).collect()
    }

    pub fn hover(&mut self, pos: At) {
        if self.at(pos).is_some() {
            self.raised = true;
        } else if self.filter.is_empty() && self.visible.iter().all(|(_, r)| pos.y < r.origin.y - px(24.)) {
            self.lower();
        }
    }

    pub fn walk(&mut self, widgets: &WidgetsSlice, forward: bool) {
        self.raised = true;
        let len = self.choices(widgets).len().max(1);
        self.index = if forward {
            (self.index + 1) % len
        } else {
            (self.index + len - 1) % len
        };
    }

    pub fn key(&mut self, k: &Keystroke, widgets: &WidgetsSlice) {
        match k.key.as_str() {
            "left" | "up" => self.walk(widgets, false),
            "right" | "down" => self.walk(widgets, true),
            "backspace" => {
                self.filter.pop();
                self.index = 0;
            }
            _ => {
                let s = k.key_char.as_deref().unwrap_or(&k.key);
                if s.chars().count() == 1 {
                    self.filter.push_str(s);
                    self.index = 0;
                }
                if s == "space" {
                    self.filter.push(' ');
                    self.index = 0;
                }
            }
        }
    }

    fn miniature(&mut self, id: &str, b: BoxPx, ui: &UiCx, cx: &mut Context<Stage>) -> Div {
        let instance = format!("hand:{id}");
        let dimensions = Size {
            w: b.size.width.as_f32() / 8.,
            h: b.size.height.as_f32() / 8.,
        };
        if self.live.get(id).is_none_or(|m| m.size != dimensions) {
            ui.engine.dispatch(Intent::Widget(WidgetIntent::Mount {
                instance: instance.clone(),
                id: au_contracts::ids::WidgetId(id.into()),
                width: dimensions.w,
                height: dimensions.h,
                config: json!({}),
            }));
            if let Some(mini) = self.live.get_mut(id) {
                mini.size = dimensions;
            }
        }
        let mini = self.live.entry(id.into()).or_insert_with(|| {
            let mut receiver = ui.engine.frame(&instance);
            let frame = receiver.borrow_and_update().clone();
            let key = id.to_owned();
            let watch = cx.spawn(async move |page, cx| {
                while receiver.changed().await.is_ok() {
                    let frame = receiver.borrow_and_update().clone();
                    if page
                        .update(cx, |stage, cx| {
                            if let Some(mini) = stage.editor.hand.live.get_mut(&key) {
                                mini.frame = frame;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            Mini {
                frame,
                tree: Default::default(),
                size: dimensions,
                _watch: watch,
            }
        });
        let mut body = div().size_full().overflow_hidden();
        if mini.frame.revision != 0 {
            body = body.child(blocks::draw(
                &mini.frame,
                b.size,
                &mut blocks::BlockCx::new(ui, &mut mini.tree, &instance, id, 8., cx),
            ));
        }
        body
    }
}

impl Editor {
    pub(super) fn draw_hand(
        &mut self,
        area: &StageArea,
        ui: &UiCx,
        animate: bool,
        window: &mut Window,
        cx: &mut Context<Stage>,
    ) -> Div {
        let widgets = ui.engine.slices().widgets.borrow().clone();
        let t = *Tokens::get(cx);
        let v = self.viewport;
        let mut avoid = self.protected(area);
        avoid.extend(self.chip.iter().flat_map(|chip| chip.boxes()));
        let hand = &mut self.hand;
        let mut result = div().absolute().inset_0();
        let choices = hand.choices(&widgets);
        hand.index = hand.index.min(choices.len().saturating_sub(1));
        let count = choices
            .len()
            .min(((v.size.width.as_f32() - 16.) / 78.).clamp(1., 9.) as usize);
        let first = hand.index.saturating_sub(count / 2).min(choices.len() - count);
        let width = ((v.size.width.as_f32() - 24.) / count.max(1) as f32).clamp(60., 132.);
        let h = width * 0.67;
        let rise = if hand.raised { 1_f32 } else { 0. };
        let rise = if animate {
            spring("raise-hand", rise, Preset::Snappy, window, cx)
        } else {
            rise
        };
        hand.visible.clear();
        let middle = (count as f32 - 1.) / 2.;
        let mut cards = Vec::new();
        for (j, i) in choices.iter().skip(first).take(count).enumerate() {
            let id = &i.id.0;
            let active = hand.raised && first + j == hand.index;
            let offset = j as f32 - middle;
            let x = v.center().x + px(offset * (width - 7.) - width / 2.);
            let y = v.bottom() - px(h * (0.54 + 0.56 * rise) + if active { 8. } else { 0. }) + px(offset.abs() * 3.);
            let mut b = BoxPx {
                origin: point(x, y),
                size: size(px(width), px(h)),
            };
            for r in &avoid {
                if b.intersects(r) {
                    b.origin.y = r.origin.y - b.size.height - px(8.);
                }
            }
            if b.origin.y < v.origin.y || avoid.iter().any(|r| r.intersects(&b)) {
                continue;
            }
            hand.visible.push((id.clone(), b));
            let mut held = false;
            if let Some(d) = &self.drag
                && matches!(&d.source,Source::Card(s) if s==id)
                && let Some(r) = d.card
            {
                let u = area.solved.unit;
                b = BoxPx::centered_at(d.to, size(px(r.w * u), px(r.h * u)));
                held = true;
            }
            let page = cx.weak_entity();
            let widget = id.clone();
            let face = BoxPx {
                origin: b.origin,
                size: size(b.size.width, (b.size.height - px(20.)).max(px(1.))),
            };
            let miniature = hand.miniature(id, face, ui, cx);
            let description = hand
                .live
                .get(id)
                .and_then(|m| m.frame.root.common.label.clone())
                .unwrap_or_default();
            let card = at(b, v)
                .id(format!("hand-{id}"))
                .debug_selector(|| format!("card-{id}"))
                .role(Role::Button)
                .aria_label(i.name.clone())
                .aria_description(description)
                .aria_selected(active)
                .cursor(gpui_kit::CursorStyle::OpenHand)
                .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                    let _ = page.update(cx, |s, cx| {
                        if let Some(a) = s.area.clone() {
                            s.add(&a, &widget, None, cx);
                        }
                    });
                })
                .rounded(px(9.))
                .overflow_hidden()
                .shadow_md()
                .border_1()
                .border_color(if active || held { t.focus } else { t.border })
                .bg(t.surface_raised)
                .text_color(t.ink)
                .text_size(px(12.))
                .child(at(face, b).child(miniature))
                .child(
                    div()
                        .absolute()
                        .left_2()
                        .bottom_0()
                        .whitespace_nowrap()
                        .child(text!(i.name.clone())),
                );
            cards.push((held, active, card));
        }
        hand.trim(ui);
        cards.sort_by_key(|(held, active, _)| (*held, *active));
        for (_, _, card) in cards {
            result = result.child(card);
        }
        if count == 0 && !hand.filter.is_empty() {
            result = result.child(
                div()
                    .absolute()
                    .bottom_3()
                    .left(px(v.size.width.as_f32() * 0.4))
                    .text_color(t.ink)
                    .child(text!(t!("editor.no-match", query = hand.filter.as_str()))),
            );
        }
        result
    }
}
