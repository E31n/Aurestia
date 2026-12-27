//! The state and drawing of a cover grid: pages, as many columns as fit, arrow keys and the saved tile size.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use au_contracts::engine::{Intent, SettingKey, SettingsIntent};
use gpui_kit::component::{ThemeStyled as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ClickEvent, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement,
    Render, Role, ScrollDelta, ScrollEvent, ScrollStrategy, StatefulInteractiveElement, Styled, Task, TestSupportExt,
    UniformListScrollHandle, Window, canvas, div, point, px, uniform_list,
};
use serde::{Deserialize, Serialize};

use super::CoverSelection;
use super::source::{GridItem, GridSource};
use crate::controls::{ContextMenuExt, skeleton};
use crate::follow::follow;
use crate::registry::UiCx;
use crate::t;
use crate::theme::Tokens;
use crate::track_list::pages::{PAGE_SIZE, Pager, Plan, SETTLE};
use gpui_kit::component::checkbox::Checkbox;

const TILE_MIN: f32 = 140.0;
const TILE_MAX: f32 = 260.0;
pub(super) const DEFAULT_TILE: f32 = 180.0;
const GAP: f32 = 16.0;
const CAPTION: f32 = 64.0;
const SAVE_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct GridConfig {
    tile_width: f32,
}

impl Default for GridConfig {
    fn default() -> Self {
        Self {
            tile_width: DEFAULT_TILE,
        }
    }
}

pub(super) type OnTotal = Rc<dyn Fn(u32, &mut App)>;

pub(super) struct GridState {
    ui: UiCx,
    source: Rc<dyn GridSource>,
    source_key: String,
    name: String,
    on_total: Option<OnTotal>,
    pager: Pager<GridItem>,
    tile_width: f32,
    cols: usize,
    container_width: f32,
    measured: Rc<Cell<f32>>,
    visible: Range<usize>,
    selection: CoverSelection,
    focus_handle: FocusHandle,
    scroll: UniformListScrollHandle,
    rest: Option<Task<()>>,
    save: Option<Task<()>>,
    dirty: bool,
}

impl GridState {
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        ui: UiCx,
        source: Rc<dyn GridSource>,
        source_key: String,
        name: String,
        initial_tile: f32,
        on_total: Option<OnTotal>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tile_width = {
            let settings = ui.engine.slices().settings.borrow();
            settings
                .ui::<GridConfig>(&name)
                .map(|config| config.tile_width)
                .unwrap_or(initial_tile)
                .clamp(TILE_MIN, TILE_MAX)
        };
        let revision = ui.engine.slices().library.borrow().revision;
        let grid = Self {
            ui,
            source,
            source_key,
            name,
            on_total,
            pager: Pager::new(revision),
            tile_width,
            cols: 1,
            container_width: 0.0,
            measured: Rc::new(Cell::new(0.0)),
            visible: 0..0,
            selection: CoverSelection::default(),
            focus_handle: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            rest: None,
            save: None,
            dirty: false,
        };
        follow(
            &grid.ui.engine.slices().settings,
            cx,
            |grid: &mut GridState, slice, _cx| {
                if let Some(config) = slice.ui::<GridConfig>(&grid.name) {
                    let width = config.tile_width.clamp(TILE_MIN, TILE_MAX);
                    if (width - grid.tile_width).abs() > 0.01 {
                        grid.tile_width = width;
                        grid.clamp_selection();
                    }
                }
            },
        );
        follow(
            &grid.ui.engine.slices().library,
            cx,
            |grid: &mut GridState, slice, cx| {
                grid.on_revision(slice.revision, cx);
            },
        );
        grid
    }

    pub fn source_key(&self) -> &str {
        &self.source_key
    }

    pub fn set_on_total(&mut self, on_total: Option<OnTotal>) {
        self.on_total = on_total;
    }

    /// Drops old pages and scrolls back to the top when the source query changes, keeping the saved tile size.
    pub fn set_source(&mut self, source: Rc<dyn GridSource>, source_key: String, cx: &mut Context<Self>) {
        self.source = source;
        self.source_key = source_key;
        self.rest = None;
        self.visible = 0..0;
        self.selection = CoverSelection::default();
        self.scroll.0.borrow().base_handle.set_offset(point(px(0.0), px(0.0)));
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        let revision = self.ui.engine.slices().library.borrow().revision;
        self.pager = Pager::new(revision);
        for page in self.pager.begin() {
            self.request_page(page, cx);
        }
    }

    fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if (width - self.container_width).abs() < 0.5 {
            return;
        }
        self.container_width = width;
        self.cols = columns_for(width, self.tile_width);
        self.clamp_selection();
        cx.notify();
    }

    fn clamp_selection(&mut self) {
        self.selection.clamp(self.pager.rows_count());
    }

    fn change_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = (self.tile_width + delta).clamp(TILE_MIN, TILE_MAX);
        if (next - self.tile_width).abs() < 0.01 {
            return;
        }
        self.tile_width = next;
        self.cols = columns_for(self.container_width, self.tile_width);
        self.clamp_selection();
        self.schedule_save(cx);
        cx.notify();
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.dirty = true;
        self.save = Some(cx.spawn(async move |grid, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = grid.update(cx, |grid, _| grid.flush_save());
        }));
    }

    fn flush_save(&mut self) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        if let Ok(value) = serde_json::to_value(GridConfig {
            tile_width: self.tile_width,
        }) {
            self.ui.engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: SettingKey::Ui(self.name.clone()),
                value,
            }));
        }
    }

    fn on_revision(&mut self, revision: u64, cx: &mut Context<Self>) {
        if let Some(plan) = self.pager.set_revision(revision) {
            self.selection = CoverSelection::default();
            self.apply_plan(plan, cx);
        }
    }

    fn apply_plan(&mut self, plan: Plan, cx: &mut Context<Self>) {
        self.rest = None;
        if plan.wait {
            self.rest = Some(cx.spawn(async move |grid, cx| {
                cx.background_executor().timer(SETTLE).await;
                let _ = grid.update(cx, |grid, cx| {
                    let pages = grid.pager.plan_rest();
                    for page in pages {
                        grid.request_page(page, cx);
                    }
                });
            }));
        } else {
            for page in plan.pages {
                self.request_page(page, cx);
            }
        }
    }

    fn request_page(&mut self, page: u32, cx: &mut Context<Self>) {
        let query = self.source.query(page * PAGE_SIZE, PAGE_SIZE);
        let revision = self.pager.revision();
        let generation = self.pager.next_generation(page, revision);
        let ui = self.ui.clone();
        let source = self.source.clone();
        let source_key = self.source_key.clone();
        let task = cx.spawn(async move |grid, cx| {
            let answer = ui.engine.query(query).await.ok().and_then(|answer| source.page(answer));
            let _ = grid.update(cx, |grid, cx| {
                if grid.source_key != source_key {
                    return;
                }
                let Some(page_data) = answer else {
                    grid.pager.failed(page, generation);
                    tracing::debug!("a cover page could not be loaded");
                    return;
                };
                let total = page_data.total;
                let items = page_data.items;
                if grid.pager.on_page_answer(page, generation, revision, items, total) {
                    grid.clamp_selection();
                    if let Some(on_total) = grid.on_total.clone() {
                        on_total(total, cx);
                    }
                    cx.notify();
                }
            });
        });
        self.pager.attach_task(page, task);
    }

    fn visible_rows(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        let cols = self.cols.max(1);
        let end = match self.pager.total() {
            Some(total) => rows.end.saturating_mul(cols).min(total as usize),
            None => rows.end.saturating_mul(cols),
        };
        let start = rows.start.saturating_mul(cols).min(end);
        let range = start..end;
        if range == self.visible {
            return;
        }
        self.visible = range.clone();
        let plan = self.pager.visible_changed(range);
        self.apply_plan(plan, cx);
    }

    fn activate(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.multiple() {
            self.selection
                .play(&self.ui, self.pager.revision(), self.source.clone(), window, cx);
        } else if let Some(item) = self.selection.cursor().and_then(|i| self.pager.current_item(i)) {
            self.ui.nav.go(item.route.clone(), cx);
        }
    }

    fn move_selection(&mut self, key: &str, mods: gpui_kit::Modifiers, cx: &mut Context<Self>) {
        let total = self.pager.rows_count();
        if total == 0 {
            return;
        }
        let cols = self.cols.max(1);
        let next = match (self.selection.cursor(), key) {
            (_, "home") => 0,
            (_, "end") => total - 1,
            (None, _) => self.visible.start.min(total - 1),
            (Some(current), key) => match key {
                "left" => current.saturating_sub(1),
                "right" => (current + 1).min(total - 1),
                "up" => current.saturating_sub(cols),
                "down" => current.saturating_add(cols).min(total - 1),
                _ => return,
            },
        };
        self.selection.select(next, mods, true, cx);
        self.scroll.scroll_to_item(next / cols, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        let total = self.pager.rows_count();
        if mods.alt || total == 0 {
            return;
        }
        if self.selection.shortcut(event, total, cx) {
            cx.notify();
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if mods.modified()
            && !matches!(
                event.keystroke.key.as_str(),
                "left" | "right" | "up" | "down" | "home" | "end"
            )
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        match key {
            "left" | "right" | "up" | "down" | "home" | "end" => {
                self.move_selection(key, mods, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            "enter" if !event.is_held => {
                self.activate(window, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            "=" | "plus" if !event.is_held => {
                self.change_size(20.0, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            "-" | "minus" if !event.is_held => {
                self.change_size(-20.0, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            _ => {}
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        if !(event.modifiers.control || event.modifiers.platform) {
            return;
        }
        let delta = match event.delta {
            ScrollDelta::Pixels(point) => point.y.as_f32(),
            ScrollDelta::Lines(point) => point.y,
        };
        if delta == 0.0 {
            return;
        }
        self.change_size(if delta > 0.0 { 20.0 } else { -20.0 }, cx);
        cx.stop_propagation();
    }
}

impl Drop for GridState {
    fn drop(&mut self) {
        self.flush_save();
    }
}

impl Render for GridState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let measured = self.measured.get();
        if measured > 0.0 {
            self.container_width = measured;
        }
        let width = if self.container_width > 0.0 {
            self.container_width
        } else {
            window.viewport_size().width.as_f32()
        };
        let cols = columns_for(width, self.tile_width).max(1);
        if cols != self.cols {
            self.cols = cols;
            self.clamp_selection();
        }
        let row_count = match self.pager.total() {
            Some(total) => (total as usize).div_ceil(cols),
            None => 4,
        };
        let list = uniform_list(
            "cover-grid-list",
            row_count,
            cx.processor(
                move |grid: &mut GridState, range: Range<usize>, window: &mut Window, cx: &mut Context<GridState>| {
                    grid.visible_rows(range.clone(), cx);
                    let tokens = *Tokens::get(cx);
                    let cols = grid.cols.max(1);
                    let width = if grid.container_width > 0.0 {
                        grid.container_width
                    } else {
                        window.viewport_size().width.as_f32()
                    };
                    let tile = tile_width_px(width, cols);
                    let row_height = tile + CAPTION;
                    let known = grid.pager.total().is_some();
                    let total = grid.pager.rows_count();
                    let mut rows = Vec::with_capacity(range.len());
                    for row_ix in range {
                        let mut row = h_flex().w_full().h(px(row_height)).gap(px(GAP)).items_start();
                        for col_ix in 0..cols {
                            let index = row_ix * cols + col_ix;
                            if known && index >= total {
                                break;
                            }
                            if !known {
                                row =
                                    row.child(div().w(px(tile)).h(px(tile)).rounded(px(8.0)).bg(tokens.surface_raised));
                            } else if let Some(item) = grid.pager.current_item(index) {
                                let GridItem {
                                    cover, title, second, ..
                                } = item;
                                let selected = grid.selection.contains(index);
                                let cursor = grid.selection.cursor() == Some(index);
                                let side = (tile - 16.).max(1.);
                                let label = format!("{title} — {second}");
                                let menu = grid.selection.menu(
                                    &grid.ui,
                                    grid.pager.revision(),
                                    grid.source.clone(),
                                    index,
                                    item.route.clone(),
                                );
                                let route = item.route.clone();
                                let art = div()
                                    .relative()
                                    .size(px(side))
                                    .flex_shrink_0()
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .child(crate::cover::cover(*cover, px(side)))
                                    .when(selected, |art| {
                                        art.child(
                                            div()
                                                .absolute()
                                                .inset_0()
                                                .rounded(px(8.))
                                                .bg(tokens.accent.opacity(0.36)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .absolute()
                                            .bottom(px(7.))
                                            .left(px(7.))
                                            .rounded(px(6.))
                                            .bg(tokens.surface)
                                            .shadow_sm()
                                            .p(px(4.))
                                            .child(
                                                Checkbox::new(("grid-check", index))
                                                    .tab_stop(false)
                                                    .accessibility_label(t!(
                                                        "kit.select-cover",
                                                        name = title.to_string()
                                                    ))
                                                    .checked(selected)
                                                    .on_click(cx.listener(move |grid, _, window, cx| {
                                                        cx.stop_propagation();
                                                        window.focus(&grid.focus_handle, cx);
                                                        let mods = window.modifiers();
                                                        if mods.shift {
                                                            grid.selection.select(index, mods, false, cx);
                                                        } else {
                                                            grid.selection.toggle(index);
                                                        }
                                                        cx.notify();
                                                    })),
                                            ),
                                    );
                                let caption = v_flex()
                                    .id(("grid-caption", index))
                                    .test_support()
                                    .w_full()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .text_color(tokens.ink)
                                            .child(title.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .line_height(px(17.))
                                            .text_color(if selected { tokens.ink } else { tokens.ink_muted })
                                            .child(second.clone()),
                                    )
                                    .on_click(cx.listener(move |grid, _: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        grid.ui.nav.go(route.clone(), cx);
                                    }));
                                let tile_element = v_flex()
                                    .id(("grid-tile", index))
                                    .test_support()
                                    .w(px(tile))
                                    .p(px(8.))
                                    .gap(px(7.))
                                    .role(Role::Button)
                                    .aria_label(label)
                                    .aria_selected(selected)
                                    .when(cursor, |this| this.aria_active_descendant())
                                    .relative()
                                    .rounded(px(12.))
                                    .cursor_pointer()
                                    .when(selected, |this| this.bg(tokens.accent.opacity(0.36)))
                                    .when(!selected, |this| {
                                        this.hover(move |style| style.bg(tokens.hover))
                                            .active(move |style| style.bg(tokens.press))
                                    })
                                    .when(cursor && !selected, |this| this.bg(tokens.hover))
                                    .child(art)
                                    .child(caption)
                                    .on_click(cx.listener(move |grid, event: &ClickEvent, window, cx| {
                                        window.focus(&grid.focus_handle, cx);
                                        grid.selection.select(index, event.modifiers(), false, cx);
                                        cx.notify();
                                    }))
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |grid, _, window, cx| {
                                            window.focus(&grid.focus_handle, cx);
                                            if !grid.selection.contains(index) {
                                                grid.selection.select(index, Default::default(), false, cx);
                                                cx.notify();
                                            }
                                        }),
                                    )
                                    .context_menu(move |popup, window, cx| menu.clone().apply(popup, window, cx));
                                row = row.child(tile_element);
                            } else {
                                row = row.child(
                                    v_flex()
                                        .w(px(tile))
                                        .gap(px(4.0))
                                        .child(skeleton(px(tile), px(tile)))
                                        .child(skeleton(px(tile * 0.7), px(12.0)))
                                        .child(skeleton(px(tile * 0.45), px(10.0))),
                                );
                            }
                        }
                        rows.push(row);
                    }
                    rows
                },
            ),
        )
        .size_full()
        .track_scroll(&self.scroll);

        let measured = self.measured.clone();
        let view = cx.entity().downgrade();
        let measure = canvas(
            move |bounds, window, cx| {
                let width = bounds.size.width.as_f32();
                if (width - measured.get()).abs() > 0.5 {
                    measured.set(width);
                    window.defer(cx, move |_window, cx| {
                        let _ = view.update(cx, |grid, cx| grid.set_width(width, cx));
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();
        let mut outer = div()
            .id("cover-grid")
            .key_context("CoverGrid")
            .role(Role::Grid)
            .aria_label(t!("kit.cover-grid"))
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|grid, event: &KeyDownEvent, window, cx| {
                grid.on_key(event, window, cx);
            }))
            .on_scroll(cx.listener(|grid, event: &ScrollEvent, _window, cx| {
                grid.on_scroll(event, cx);
            }))
            .relative()
            .size_full()
            .text_color(tokens.ink)
            .child(measure)
            .child(list);
        if self.focus_handle.is_focused(window) && window.last_input_was_keyboard() {
            outer = outer.focus_ring_style(window, cx);
        }
        outer
    }
}

/// Picks a column count whose tiles sit as close to `preferred` as the width allows, between 140 and 260 px.
fn columns_for(width: f32, preferred: f32) -> usize {
    if width <= 0.0 {
        return 1;
    }
    let preferred = preferred.clamp(TILE_MIN, TILE_MAX);
    let count = |n: usize| (width - GAP * (n.saturating_sub(1)) as f32) / n as f32;
    let mut n = (((width + GAP) / (preferred + GAP)).floor() as usize).max(1);
    while n > 1 && count(n) < TILE_MIN {
        n -= 1;
    }
    while count(n) > TILE_MAX && count(n + 1) >= TILE_MIN {
        n += 1;
    }
    n
}

fn tile_width_px(width: f32, cols: usize) -> f32 {
    if width <= 0.0 {
        return DEFAULT_TILE;
    }
    let cols = cols.max(1);
    let usable = width - GAP * (cols.saturating_sub(1)) as f32;
    let tile = usable / cols as f32;
    tile.clamp(TILE_MIN.min(width), TILE_MAX)
}
