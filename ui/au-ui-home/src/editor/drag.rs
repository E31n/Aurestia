//! Keep the point in the grabbed tile in window pixels. The proposed edit lives in canvas units.
use std::rc::Rc;

use super::snap_with_spacing;
use au_contracts::home::{Hero, Layout, LayoutKind, Rect, TileMove};
use au_home::edit::Guide;
use gpui_kit::{Context, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Window, point, px};

use super::{At, BoxPx, Edges, drag_scene, info, layout, make_room, room::canvas};
use crate::scene::adjust_hero;
use crate::stage::Stage;
use crate::{Hit, StageArea, TileArea};

pub(super) enum Source {
    Sky(Vec<String>),
    Tile(String, Edges),
    Card(String),
    /// As it was when it was taken hold of.
    Hero(Hero),
}

pub(super) struct Drag {
    pub area: Rc<StageArea>,
    pub from: At,
    pub to: At,
    pub source: Source,
    pub active: bool,
    was_selected: bool,
    pub moves: Vec<TileMove>,
    pub guides: Vec<Guide>,
    pub gaps: Vec<Rect>,
    pub give: At,
    pub lean: At,
    pub card: Option<Rect>,
}

impl Drag {
    pub fn moving(&self) -> bool {
        self.active && matches!(&self.source,Source::Tile(_,e) if *e==Edges::default())
    }

    pub fn band(&self) -> BoxPx {
        BoxPx::from_corners(
            point(self.from.x.min(self.to.x), self.from.y.min(self.to.y)),
            point(self.from.x.max(self.to.x), self.from.y.max(self.to.y)),
        )
    }
}

pub(super) fn target(area: &StageArea, at: At, touch: bool) -> Option<(&TileArea, Edges)> {
    let tile = area
        .tiles
        .iter()
        .rev()
        .find(|t| t.bounds.contains(&at))
        .or_else(|| area.tiles.iter().rev().find(|t| Edges::handle(t.bounds, at).is_some()));
    if let Some(tile) = tile {
        return Some((tile, Edges::hit(tile.bounds, at)));
    }
    if touch && let Some(Hit::Tile { id, .. }) = area.hit(at, true) {
        return Some((area.tiles.iter().find(|t| t.id == id)?, Edges::default()));
    }
    None
}

pub(super) fn translate(layout: &Layout, kind: LayoutKind, ids: &[String], mut dx: f32, mut dy: f32) -> Vec<TileMove> {
    let (w, h) = canvas(kind);
    let group: Vec<_> = layout
        .tiles
        .iter()
        .filter(|t| !t.locked && ids.contains(&t.id))
        .collect();
    for tile in &group {
        let r = tile.rect;
        dx = dx.clamp(-r.x, (w - r.x - r.w).max(-r.x));
        dy = dy.clamp(-r.y, (h - r.y - r.h).max(-r.y));
    }
    let mut steps: Vec<_> = group
        .iter()
        .map(|tile| {
            let r = tile.rect;
            TileMove {
                id: tile.id.clone(),
                rect: Rect {
                    x: r.x + dx,
                    y: r.y + dy,
                    ..r
                },
            }
        })
        .collect();
    steps.extend(make_room(layout, kind, &steps));
    steps
}

impl Stage {
    pub(crate) fn editor_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(area) = self.area.clone() else { return false };
        let pos = e.position;
        if !self.editor.sheet.open() && self.press_bar(e, window, cx) {
            return true;
        }
        let open = self.editor.settings.is_some();
        if open && self.press_settings(e, window, cx) {
            return true;
        }
        if e.button != MouseButton::Left {
            return self.editor.loose;
        }
        if self.editor.sheet.open() {
            if self.editor.sheet.on_close(self.editor.viewport, pos)
                || !self.editor.sheet.contains(self.editor.viewport, pos)
            {
                self.editor.sheet.clear(&self.ui);
                cx.notify();
                return true;
            }
            if self.editor.sheet.at(pos).is_none() {
                return true;
            }
        } else if self.press_chip(pos, cx) {
            return true;
        }
        self.settle_hero(cx);
        if !self.editor.sheet.open() && self.editor.loose && self.editor.art.mirror.is_some_and(|b| b.contains(&pos)) {
            self.mirror_hero(cx);
            return true;
        }
        if !self.editor.sheet.open() && e.click_count == 2 && area.hit(pos, false) == Some(Hit::Scene) {
            self.open_sheet(window, cx);
            return true;
        }
        if self.editor.grip.is_some_and(|b| b.contains(&pos))
            && !matches!(area.hit(pos, window.last_input_was_touch()), Some(Hit::Tile { .. }))
        {
            self.toggle(cx);
            return true;
        }
        if !self.editor.loose {
            return false;
        }
        self.start_drag(area, e, open, window, cx)
    }

    fn start_drag(
        &mut self,
        area: Rc<StageArea>,
        e: &MouseDownEvent,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let pos = e.position;
        let home = self.ui.engine.slices().home.borrow().clone();
        let editor = &mut self.editor;
        editor.art.chosen = false;
        let mut was_selected = false;
        let source = if let Some(id) = editor.sheet.at(pos) {
            Source::Card(id.to_owned())
        } else {
            let touch = window.last_input_was_touch();
            let handle = area
                .tiles
                .iter()
                .rev()
                .filter(|t| editor.selected.contains(&t.id))
                .find_map(|t| Edges::handle(t.bounds, pos).map(|e| (t, e)));
            if let Some((tile, edges)) = handle.or_else(|| target(&area, pos, touch)) {
                if let Some(body) = self.tiles.get(&tile.id) {
                    body.read(cx).focus.clone().focus(window, cx);
                }
                was_selected = !open && !e.modifiers.shift && editor.selected.contains(&tile.id);
                if e.modifiers.shift {
                    if editor.selected.contains(&tile.id) {
                        editor.selected.retain(|s| s != &tile.id);
                        cx.notify();
                        return true;
                    }
                    editor.selected.push(tile.id.clone());
                } else if !editor.selected.contains(&tile.id) || edges != Edges::default() {
                    editor.selected = vec![tile.id.clone()];
                }
                if layout(&home.doc, area.kind)
                    .tiles
                    .iter()
                    .any(|t| t.id == tile.id && t.locked)
                {
                    cx.notify();
                    return true;
                }
                Source::Tile(tile.id.clone(), edges)
            } else if area.hit(pos, touch) == Some(Hit::Character)
                && let Some(hero) = editor.art.hero(&home.doc)
            {
                editor.selected.clear();
                editor.art.chosen = true;
                Source::Hero(hero)
            } else if open {
                return true;
            } else {
                if !e.modifiers.shift {
                    was_selected = !editor.selected.is_empty();
                    editor.selected.clear();
                }
                Source::Sky(editor.selected.clone())
            }
        };
        editor.drag = Some(Drag {
            area,
            source,
            from: pos,
            to: pos,
            active: false,
            was_selected,
            moves: Vec::new(),
            guides: Vec::new(),
            gaps: Vec::new(),
            give: At::default(),
            lean: At::default(),
            card: None,
        });
        cx.notify();
        true
    }

    pub(crate) fn editor_motion(&mut self, pos: At, mods: Modifiers, cx: &mut Context<Self>) {
        let editor = &mut self.editor;
        let was_near = editor.near_grip();
        editor.pointer = Some(pos);
        editor.hover_chip(pos, cx);
        if was_near != editor.near_grip() {
            cx.notify();
        }
        if !editor.loose {
            return;
        }
        cx.notify();
        let Some(d) = &mut editor.drag else {
            return;
        };
        let delta = pos - d.from;
        let change = pos - d.to;
        if change != At::default() {
            d.lean = point(
                px(change.x.as_f32().clamp(-2., 2.)),
                px(change.y.as_f32().clamp(-2., 2.)),
            );
        }
        d.to = pos;
        d.active |= delta.x.abs() > px(3.) || delta.y.abs() > px(3.);
        if !d.active {
            return;
        }
        let area = &d.area;
        let u = area.solved.unit.max(0.001);
        let slices = self.ui.engine.slices();
        let home = slices.home.borrow().clone();
        let widgets = slices.widgets.borrow().clone();
        let layout = layout(&home.doc, area.kind);
        match &d.source {
            Source::Sky(base) => {
                drag_scene(area, d.from, pos);
                let band = d.band();
                editor.selected = base.clone();
                for t in &area.tiles {
                    if band.intersects(&t.bounds) && !editor.selected.contains(&t.id) {
                        editor.selected.push(t.id.clone());
                    }
                }
            }
            Source::Hero(hero) => {
                let hero = adjust_hero(hero, area, d.from, pos, 1.);
                editor.art.show(&home.doc, hero, None);
            }
            Source::Card(widget) => {
                if d.card.is_none() && editor.sheet.at(pos) == Some(widget.as_str()) {
                    return;
                }
                if let Some(i) = info(&widgets, widget) {
                    let (w, h) = canvas(area.kind);
                    let local = pos - area.bounds.origin;
                    let mut r = super::room::default_rect(i, area.kind);
                    r.x = local.x.as_f32() / u - r.w / 2.;
                    r.y = local.y.as_f32() / u - r.h / 2.;
                    let (mut rect, guides, gaps) = snap_with_spacing(layout, &[], r, mods.alt);
                    rect.x = rect.x.clamp(0., w - rect.w);
                    rect.y = rect.y.clamp(0., h - rect.h);
                    d.card = Some(rect);
                    d.guides = guides;
                    d.gaps = gaps;
                }
            }
            Source::Tile(id, edges) => {
                let Some(tile) = layout.tiles.iter().find(|t| &t.id == id) else {
                    return;
                };
                let r = tile.rect;
                if *edges != Edges::default() {
                    let (rect, give) = edges.pull(r, delta, u, area.kind, info(&widgets, &tile.widget));
                    d.give = give;
                    d.moves = vec![TileMove { id: id.clone(), rect }];
                } else {
                    let ids: Vec<_> = editor.selected.iter().map(String::as_str).collect();
                    let raw = Rect {
                        x: r.x + delta.x.as_f32() / u,
                        y: r.y + delta.y.as_f32() / u,
                        ..r
                    };
                    let (rect, guides, gaps) = snap_with_spacing(layout, &ids, raw, mods.alt);
                    d.guides = guides;
                    d.gaps = gaps;
                    d.moves = translate(layout, area.kind, &editor.selected, rect.x - r.x, rect.y - r.y);
                }
            }
        }
    }

    pub(crate) fn editor_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if !self.editor.dragging() {
            return;
        }
        self.editor_motion(e.position, e.modifiers, cx);
        let Some(d) = self.editor.drag.take() else { return };
        match d.source {
            Source::Sky(_) if !d.active && !d.was_selected => self.toggle(cx),
            Source::Sky(_) => {}
            Source::Hero(_) => self.settle_hero(cx),
            Source::Card(widget) => {
                if self.editor.inside(e.position) {
                    self.add(&d.area, &widget, d.card, cx);
                } else {
                    self.editor.sheet.clear(&self.ui);
                }
            }
            Source::Tile(_, edges) => {
                if !d.active {
                    if d.was_selected {
                        self.open_settings(cx);
                    }
                } else if edges == Edges::default() && super::bar::bottom(self.editor.viewport).contains(&e.position) {
                    let area = self.area.clone().unwrap_or(d.area);
                    self.remove_selected(&area, cx);
                } else {
                    self.move_tiles(&d.area, d.moves, edges != Edges::default(), cx);
                }
            }
        }
        cx.notify();
    }
}
