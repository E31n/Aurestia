//! Mount only the visible rows and, during a drag, the one preview under the pointer.
use au_contracts::engine::{Intent, WidgetIntent, WidgetsSlice};
use au_contracts::home::{EditOp, Rect, Size, Tile, TileStyle};
use au_contracts::widget::{WidgetFrame, WidgetInfo};
use au_theme::skin::ResolvedSkin;
use au_ui_kit::{
    IconName, Tokens, UiCx, colour,
    controls::{field, field_state},
    t,
};
use gpui_kit::component::{
    Icon,
    input::{InputEvent, InputState},
    tooltip::Tooltip,
};
use gpui_kit::{
    AccessibleAction, Context, Div, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _,
    Keystroke, ParentElement as _, Pixels, Role, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    Window, div, point, px, size, text,
};
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

use super::{
    At, BoxPx, Editor,
    drag::Source,
    info, layout,
    room::{default_rect, free, unique_id},
};
use crate::{StageArea, area::at, blocks, material, stage::Stage};

mod characters;
use characters::Gallery;

enum Choice<'a> {
    Tile(&'a WidgetInfo),
    Character(usize),
}

struct Mini {
    frame: Arc<WidgetFrame>,
    tree: blocks::BlockTree,
    size: Size,
    _watch: Task<()>,
}

#[derive(Default)]
pub(super) struct Sheet {
    search: Option<Search>,
    gallery: Option<Gallery>,
    first: usize,
    scroll: f32,
    close: bool,
    filter: String,
    index: usize,
    visible: Vec<(String, BoxPx)>,
    live: HashMap<String, Mini>,
}

struct Search {
    input: Entity<InputState>,
    close: FocusHandle,
    grid: FocusHandle,
    _change: Subscription,
}

struct Grid {
    panel: BoxPx,
    field: BoxPx,
    close: BoxPx,
    rows: usize,
    cols: usize,
}

impl Grid {
    fn new(view: BoxPx) -> Self {
        let w = (view.size.width - px(48.)).max(px(1.)).min(px(1000.));
        let h = (view.size.height * 0.6).min(px(440.));
        let panel = BoxPx {
            origin: point(view.center().x - w / 2., view.bottom() - px(76.) - h),
            size: size(w, h),
        };
        let field = BoxPx {
            origin: panel.origin + point(px(16.), px(12.)),
            size: size((w - px(78.)).max(px(1.)), px(36.)),
        };
        let close = BoxPx {
            origin: point(panel.right() - px(48.), field.origin.y),
            size: size(px(36.), px(36.)),
        };
        let cols = (((w.as_f32() - 32. + 12.) / 232.).floor() as usize).max(1);
        let rows = (((h.as_f32() - 60.) / 132.).floor() as usize).max(1);
        Self {
            panel,
            field,
            close,
            rows,
            cols,
        }
    }

    fn card(&self, index: usize) -> BoxPx {
        let stride = (self.panel.size.width - px(20.)) / self.cols as f32;
        let pitch = (self.panel.size.height - px(60.)) / self.rows as f32;
        let origin = self.panel.origin
            + point(
                px(16.) + stride * (index % self.cols) as f32,
                px(60.) + pitch * (index / self.cols) as f32,
            );
        BoxPx {
            origin,
            size: size((stride - px(12.)).max(px(1.)), (pitch - px(12.)).max(px(1.))),
        }
    }

    fn last(&self, n: usize) -> usize {
        n.div_ceil(self.cols).saturating_sub(self.rows)
    }
}

impl Stage {
    pub(crate) fn close_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.sheet.open() {
            self.editor.sheet.clear_in(&self.ui, window, cx);
            self.editor.cancel();
            cx.notify();
        }
    }

    pub(crate) fn editor_scroll(&mut self, pos: At, delta: Pixels, control: bool, cx: &mut Context<Self>) {
        if self.editor.sheet.open() {
            let grid = Grid::new(self.editor.viewport);
            if grid.panel.contains(&pos) && delta != px(0.) {
                let sheet = &mut self.editor.sheet;
                let widgets = self.ui.engine.slices().widgets.borrow().clone();
                let count = sheet.choices(&widgets).len();
                sheet.scroll -= delta.as_f32();
                if sheet.scroll.abs() >= 24. {
                    let step = if sheet.scroll > 0. { 1 } else { -1 };
                    sheet.scroll = 0.;
                    sheet.first = sheet.first.saturating_add_signed(step).min(grid.last(count));
                    sheet.index = sheet.index.clamp(
                        sheet.first * grid.cols,
                        ((sheet.first + grid.rows) * grid.cols - 1).min(count.saturating_sub(1)),
                    );
                    cx.notify();
                }
            }
        } else if control && let Some(area) = &self.area {
            super::zoom_out(area);
        } else {
            self.scale_hero(pos, delta, cx);
        }
    }

    pub(super) fn open_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.loose {
            self.toggle(cx);
        }
        self.finish_settings(true, true, window, cx);
        self.editor.cancel();
        self.editor.bars.blur();
        self.editor.sheet.clear(&self.ui);
        self.start_search(window, cx);
    }

    pub(super) fn open_characters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editor.loose {
            self.toggle(cx);
        }
        self.editor.cancel();
        self.editor.sheet.clear(&self.ui);
        self.editor.art.cancel_import();
        self.editor.sheet.gallery = Some(Gallery::new(&self.ui.engine.slices().home.borrow()));
        self.start_search(window, cx);
    }

    fn start_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = field_state(self.editor.sheet.prompt(), window, cx);
        let change = cx.subscribe_in(&input, window, |stage, state, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                let sheet = &mut stage.editor.sheet;
                sheet.filter = state.read(cx).value().to_string();
                sheet.index = 0;
                sheet.first = 0;
                sheet.close = false;
                cx.notify();
            }
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        self.editor.sheet.search = Some(Search {
            input,
            close: cx.focus_handle(),
            grid: cx.focus_handle(),
            _change: change,
        });
        cx.notify();
    }

    pub(super) fn sheet_key(&mut self, k: &Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let grid = Grid::new(self.editor.viewport);
        let sheet = &mut self.editor.sheet;
        let Some(search) = &sheet.search else { return false };
        let widgets = self.ui.engine.slices().widgets.borrow().clone();
        let choices = sheet.choices(&widgets);
        let count = choices.len();
        let key = k.key.as_str();
        let typing = search.input.focus_handle(cx).is_focused(window);
        if typing {
            sheet.close = false;
        }
        match key {
            "escape" => {
                sheet.clear_in(&self.ui, window, cx);
                self.editor.cancel();
            }
            "enter" | "space" if sheet.close => sheet.clear_in(&self.ui, window, cx),
            "enter" | "space" if key == "enter" || !typing => {
                match choices.get(sheet.index) {
                    Some(Choice::Character(id)) => self.choose_character(*id, window, cx),
                    Some(Choice::Tile(i)) => {
                        if let Some(area) = self.area.clone() {
                            self.add(&area, &i.id.0, None, cx);
                        }
                    }
                    None => {}
                }
                if !self.editor.sheet.open() && typing {
                    window.blur(cx);
                }
            }
            "tab" | "left" | "right" | "up" | "down" => {
                let tab = key == "tab";
                let back = key == "left" || key == "up" || tab && k.modifiers.shift;
                let last = count.saturating_sub(1);
                if tab && ((typing && !back) || (!typing && !sheet.close && back && sheet.index == 0)) {
                    sheet.close = true;
                    search.close.focus(window, cx);
                } else if tab
                    && ((sheet.close && back)
                        || (!typing && !sheet.close && !back && sheet.index == last)
                        || count == 0)
                {
                    sheet.close = false;
                    search.input.focus_handle(cx).focus(window, cx);
                } else if count > 0 {
                    let step = if matches!(key, "up" | "down") { grid.cols } else { 1 };
                    sheet.index = if tab && (typing || sheet.close) {
                        if back { last } else { 0 }
                    } else if back {
                        sheet.index.saturating_sub(step)
                    } else {
                        (sheet.index + step).min(last)
                    };
                    sheet.close = false;
                    search.grid.focus(window, cx);
                    let row = sheet.index / grid.cols;
                    sheet.first = sheet.first.clamp((row + 1).saturating_sub(grid.rows), row);
                }
            }
            _ => {
                if !typing && (k.key_char.is_some() || key == "backspace") {
                    search.input.focus_handle(cx).focus(window, cx);
                    sheet.close = false;
                }
                return false;
            }
        }
        cx.notify();
        true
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
        self.editor.sheet.clear(&self.ui);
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

impl Sheet {
    fn prompt(&self) -> gpui_kit::SharedString {
        if self.gallery.is_some() {
            t!("editor.search-characters")
        } else {
            t!("editor.search")
        }
    }

    fn choices<'a>(&self, widgets: &'a WidgetsSlice) -> Vec<Choice<'a>> {
        let query = self.filter.trim().to_lowercase();
        if let Some(gallery) = &self.gallery {
            return gallery.matches(&query).map(Choice::Character).collect();
        }
        widgets
            .installed
            .iter()
            .filter(|i| i.name.to_lowercase().contains(&query))
            .map(Choice::Tile)
            .collect()
    }

    pub fn adding(&self) -> bool {
        self.open() && self.gallery.is_none()
    }

    pub fn open(&self) -> bool {
        self.search.is_some()
    }

    pub fn clear(&mut self, ui: &UiCx) {
        self.visible.clear();
        self.trim(ui);
        *self = Self::default();
    }

    /// Close the sheet and release its search field's focus so lobby shortcuts resume immediately.
    pub fn clear_in(&mut self, ui: &UiCx, window: &mut Window, cx: &mut gpui_kit::App) {
        if self
            .search
            .as_ref()
            .is_some_and(|s| s.input.focus_handle(cx).is_focused(window))
        {
            window.blur(cx);
        }
        self.clear(ui);
    }

    pub fn on_close(&self, view: BoxPx, pos: At) -> bool {
        self.open() && Grid::new(view).close.contains(&pos)
    }

    pub fn contains(&self, view: BoxPx, pos: At) -> bool {
        self.open() && Grid::new(view).panel.contains(&pos)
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

    fn miniature(
        &mut self,
        id: &str,
        b: BoxPx,
        dimensions: Size,
        ui: &UiCx,
        window: &mut Window,
        cx: &mut Context<Stage>,
    ) -> Div {
        // As it will look in this lobby. Its inks are made for its own paper, not for the sheet.
        let unit = b.size.width.as_f32() / dimensions.w;
        let slices = ui.engine.slices();
        let (skin, folder) = {
            let home = slices.home.borrow();
            (
                ResolvedSkin::new(&home.skin, &slices.theme.borrow().tokens),
                home.skin.id.strip_prefix("aurestia.").map(str::to_owned),
            )
        };
        let look = skin.tile(&TileStyle::default());
        let edge = look.pad.min(dimensions.w.min(dimensions.h) / 4.);
        let dimensions = Size {
            w: dimensions.w - edge * 2.,
            h: dimensions.h - edge * 2.,
        };
        let pad = px(edge * unit);
        let instance = format!("hand:{id}");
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
                            if let Some(mini) = stage.editor.sheet.live.get_mut(&key) {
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
        let family = material::family(&look.font, folder.as_deref(), cx);
        let mut body =
            div()
                .size_full()
                .relative()
                .child(material::surface(&look, b, unit, folder.as_deref(), window, cx));
        if mini.frame.revision != 0 {
            let space = size(b.size.width - pad * 2., b.size.height - pad * 2.);
            body = body.child(
                div()
                    .absolute()
                    .left(pad)
                    .top(pad)
                    .w(space.width)
                    .h(space.height)
                    .overflow_hidden()
                    .font_family(family)
                    .font_weight(FontWeight(f32::from(look.font.weight)))
                    .text_color(colour(look.ink))
                    .child(blocks::draw(
                        &mini.frame,
                        space,
                        &mut blocks::BlockCx::new(ui, &mut mini.tree, &instance, id, unit, cx),
                    )),
            );
        }
        body
    }
}

impl Sheet {
    fn card(
        &mut self,
        i: &WidgetInfo,
        b: BoxPx,
        active: bool,
        ui: &UiCx,
        window: &mut Window,
        cx: &mut Context<Stage>,
    ) -> impl gpui_kit::IntoElement + use<> {
        let id = &i.id.0;
        let t = *Tokens::get(cx);
        let dimensions = Size {
            w: i.default.w.max(1.),
            h: i.default.h.max(1.),
        };
        let height = (b.size.height - px(28.)).max(px(1.));
        let unit = ((b.size.width.as_f32() - 20.) / dimensions.w)
            .min((height.as_f32() - 20.) / dimensions.h)
            .max(0.01);
        let face = BoxPx::centered_at(
            point(b.center().x, b.origin.y + height / 2.),
            size(px(unit * dimensions.w), px(unit * dimensions.h)),
        );
        let miniature = self.miniature(id, face, dimensions, ui, window, cx);
        let description = self
            .live
            .get(id)
            .and_then(|m| m.frame.root.common.label.clone())
            .unwrap_or_default();
        let widget = id.clone();
        let page = cx.weak_entity();
        let mut card = div()
            .relative()
            .size_full()
            .id(format!("sheet-{id}"))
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
            .rounded(px(12.))
            .overflow_hidden()
            .bg(t.surface_raised)
            .hover(move |style| style.bg(t.pressable(0.12)))
            .text_color(t.ink)
            .text_size(px(13.))
            .child(at(face, b).child(miniature))
            .child(
                div()
                    .absolute()
                    .bottom(px(8.))
                    .left(px(10.))
                    .right(px(10.))
                    .text_center()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(text!(i.name.clone())),
            );
        if active && let Some(search) = &self.search {
            card = card.track_focus(&search.grid).child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(12.))
                    .border_2()
                    .border_color(t.focus),
            );
        }
        card
    }

    fn header(&self, grid: &Grid, cx: &Context<Stage>) -> Div {
        let mut header = div().absolute().inset_0();
        if let Some(search) = &self.search {
            let label = t!("editor.close");
            let page = cx.weak_entity();
            let t = *Tokens::get(cx);
            let mut close = at(grid.close, grid.panel)
                .id("close-sheet")
                .debug_selector(|| "close-sheet".into())
                .track_focus(&search.close)
                .role(Role::Button)
                .aria_label(label.clone())
                .cursor_pointer()
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
                    let _ = page.update(cx, |s, cx| {
                        s.editor.sheet.clear_in(&s.ui, window, cx);
                        cx.notify();
                    });
                })
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(10.))
                .text_color(t.ink)
                .hover(move |style| style.bg(t.hover))
                .child(Icon::new(IconName::Close).size(px(18.)));
            if self.close {
                close = close.bg(t.accent_soft);
            }
            header = header
                .child(at(grid.field, grid.panel).child(field(&search.input, self.prompt()).w_full()))
                .child(close);
        }
        header
    }
}

impl Editor {
    pub(crate) fn in_search(&self, p: At) -> bool {
        self.sheet.open() && Grid::new(self.viewport).field.contains(&p)
    }

    pub(super) fn draw_sheet(
        &mut self,
        area: &StageArea,
        ui: &UiCx,
        window: &mut Window,
        cx: &mut Context<Stage>,
    ) -> Div {
        let t = *Tokens::get(cx);
        let v = self.viewport;
        let sheet = &mut self.sheet;
        let mut layer = div().absolute().inset_0();
        sheet.visible.clear();
        if let Some(d) = &self.drag
            && let Source::Card(id) = &d.source
            && let Some(r) = d.card
        {
            let u = area.solved.unit;
            let b = BoxPx::centered_at(d.to, size(px(r.w * u), px(r.h * u)));
            let preview = sheet.miniature(id, b, Size { w: r.w, h: r.h }, ui, window, cx);
            sheet.visible.push((id.clone(), b));
            layer = layer.child(at(b, v).child(preview));
        } else if sheet.open() {
            let widgets = ui.engine.slices().widgets.borrow().clone();
            let grid = Grid::new(v);
            let choices = sheet.choices(&widgets);
            sheet.first = sheet.first.min(grid.last(choices.len()));
            sheet.index = sheet.index.min(choices.len().saturating_sub(1));
            let start = sheet.first * grid.cols;
            let mut panel = at(grid.panel, v)
                .debug_selector(|| "editor-sheet".into())
                .rounded(px(20.))
                .shadow_lg()
                .bg(t.sheet_strong)
                .overflow_hidden()
                .child(sheet.header(&grid, cx));
            if let Some(gallery) = &mut sheet.gallery {
                gallery.begin(!sheet.filter.trim().is_empty() && choices.len() == 1);
            }
            for (j, i) in choices.iter().skip(start).take(grid.cols * grid.rows).enumerate() {
                let b = grid.card(j);
                let active = !sheet.close && start + j == sheet.index;
                let slot = at(b, grid.panel);
                match i {
                    Choice::Tile(i) => {
                        sheet.visible.push((i.id.0.clone(), b));
                        panel = panel.child(slot.child(sheet.card(i, b, active, ui, window, cx)));
                    }
                    Choice::Character(id) => {
                        if let Some(gallery) = &mut sheet.gallery {
                            panel =
                                panel.child(slot.child(gallery.card(*id, b, active, sheet.search.as_ref(), ui, cx)));
                        }
                    }
                }
            }
            if let Some(gallery) = &mut sheet.gallery {
                gallery.trim();
            }
            if choices.is_empty() {
                panel = panel.child(
                    div()
                        .absolute()
                        .top(px(72.))
                        .left(px(16.))
                        .text_color(t.ink_muted)
                        .child(text!(t!("editor.no-match", query = sheet.filter.as_str()))),
                );
            } else if choices.len() > grid.cols * grid.rows {
                let rows = choices.len().div_ceil(grid.cols);
                let track = (grid.panel.size.height - px(80.)).max(px(1.));
                panel = panel.child(
                    div()
                        .absolute()
                        .right(px(5.))
                        .w(px(4.))
                        .rounded_full()
                        .bg(t.ink_subtle)
                        .top(px(60.) + track * (sheet.first as f32 / rows as f32))
                        .h(track * (grid.rows as f32 / rows as f32)),
                );
            }
            layer = layer.child(panel);
        }
        sheet.trim(ui);
        layer
    }
}
