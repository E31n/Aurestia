//! Changing a lobby, with undo and snapping.

use std::collections::VecDeque;

use au_contracts::home::{EditError, EditOp, HomeDoc, Layout, LayoutKind, Point, Rect, Size, Tile, TileMove};

use crate::doc::{canvas, validate};

const MAX_TILES: usize = 60;
const KEEP_UNDO: usize = 100;
const SNAP_RANGE: f32 = 1.5;
const PLACE_MARGIN: f32 = 2.0;

/// One line the screen draws while snapping, in lobby units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Guide {
    /// A line at `x`, from the top to the bottom of the canvas.
    Vertical(f32),
    /// A line at `y`, from the left to the right of the canvas.
    Horizontal(f32),
}

/// Applies one edit to a copy of `doc`. An edit that cannot be done returns an error and changes nothing.
pub fn apply(doc: &HomeDoc, op: &EditOp) -> Result<HomeDoc, EditError> {
    let mut next = doc.clone();
    match op {
        EditOp::MoveTiles { layout, tiles } => {
            let target = layout_mut(&mut next, *layout);
            for step in tiles {
                let tile = target
                    .tiles
                    .iter_mut()
                    .find(|tile| tile.id.as_str() == step.id.as_str())
                    .ok_or(EditError::NoSuchTile)?;
                if !tile.locked {
                    tile.rect = step.rect;
                }
            }
        }
        EditOp::AddTile { layout, tile } => {
            let target = layout_mut(&mut next, *layout);
            if target.tiles.iter().any(|old| old.id.as_str() == tile.id.as_str()) {
                return Err(EditError::DuplicateId);
            }
            if target.tiles.len() >= MAX_TILES {
                return Err(EditError::TooManyTiles);
            }
            target.tiles.push(tile.clone());
        }
        EditOp::RemoveTiles { layout, tiles } => {
            let target = layout_mut(&mut next, *layout);
            for id in tiles {
                if !target.tiles.iter().any(|tile| tile.id == id.as_str()) {
                    return Err(EditError::NoSuchTile);
                }
            }
            target.tiles.retain(|tile| !tiles.contains(&tile.id));
        }
        EditOp::SetTile { layout, tile } => {
            let target = layout_mut(&mut next, *layout);
            let existing = target
                .tiles
                .iter_mut()
                .find(|old| old.id.as_str() == tile.id.as_str())
                .ok_or(EditError::NoSuchTile)?;
            *existing = tile.clone();
        }
        EditOp::Reorder { layout, tile, to } => {
            let target = layout_mut(&mut next, *layout);
            let from = target
                .tiles
                .iter()
                .position(|old| old.id.as_str() == tile.as_str())
                .ok_or(EditError::NoSuchTile)?;
            let moved = target.tiles.remove(from);
            let to = (*to as usize).min(target.tiles.len());
            target.tiles.insert(to, moved);
        }
        EditOp::SetScene { scene } => next.scene = scene.clone(),
        EditOp::SetHero { hero } => next.hero = hero.clone(),
        EditOp::SetSkin { skin } => next.skin = skin.clone(),
        EditOp::SetMotion { motion } => next.motion = motion.clone(),
        EditOp::ResetLayout { layout } => *layout_mut(&mut next, *layout) = Layout::default(),
        _ => return Err(EditError::Invalid("this edit is not supported".into())),
    }
    Ok(validate(&next).doc)
}

fn layout_mut(doc: &mut HomeDoc, kind: LayoutKind) -> &mut Layout {
    match kind {
        LayoutKind::Portrait => &mut doc.layouts.portrait,
        _ => &mut doc.layouts.landscape,
    }
}

/// Undo and redo for one lobby. Keeps the last 100 changes; a drag is one change.
#[derive(Clone, Debug, PartialEq)]
pub struct History {
    current: HomeDoc,
    undo: VecDeque<HomeDoc>,
    redo: Vec<HomeDoc>,
    drag: u32,
    drag_recorded: bool,
    started: bool,
}

impl History {
    /// Starts with `initial`, with nothing to undo.
    pub fn new(initial: HomeDoc) -> Self {
        Self {
            current: initial,
            undo: VecDeque::new(),
            redo: Vec::new(),
            drag: 0,
            drag_recorded: false,
            started: true,
        }
    }

    /// The document as it is now.
    pub fn current(&self) -> &HomeDoc {
        &self.current
    }

    /// Makes `doc` the current document, as one undo step (or part of the open drag).
    pub fn push(&mut self, doc: HomeDoc) {
        if !self.started {
            self.current = doc;
            self.started = true;
            self.undo.clear();
            self.redo.clear();
            return;
        }
        if self.drag > 0 {
            if !self.drag_recorded {
                self.remember();
                self.drag_recorded = true;
            }
            self.current = doc;
        } else {
            self.remember();
            self.current = doc;
        }
    }

    /// Steps back one change, or one drag. `None` when there is nothing to undo.
    pub fn undo(&mut self) -> Option<&HomeDoc> {
        self.cancel_drag();
        let previous = self.undo.pop_back()?;
        let current = std::mem::replace(&mut self.current, previous);
        self.redo.push(current);
        Some(&self.current)
    }

    /// Repeats the change that was undone last. `None` when there is nothing to redo.
    pub fn redo(&mut self) -> Option<&HomeDoc> {
        self.cancel_drag();
        let next = self.redo.pop()?;
        let current = std::mem::replace(&mut self.current, next);
        if self.undo.len() >= KEEP_UNDO {
            self.undo.pop_front();
        }
        self.undo.push_back(current);
        Some(&self.current)
    }

    /// Starts a drag. Every `push` until `end_drag` becomes one undo step.
    pub fn begin_drag(&mut self) {
        if self.drag == 0 {
            self.drag_recorded = false;
        }
        self.drag = self.drag.saturating_add(1);
    }

    /// Ends the open drag.
    pub fn end_drag(&mut self) {
        self.drag = self.drag.saturating_sub(1);
        if self.drag == 0 {
            self.drag_recorded = false;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn remember(&mut self) {
        let previous = std::mem::take(&mut self.current);
        if self.undo.len() >= KEEP_UNDO {
            self.undo.pop_front();
        }
        self.undo.push_back(previous);
        self.redo.clear();
    }

    fn cancel_drag(&mut self) {
        self.drag = 0;
        self.drag_recorded = false;
    }
}

impl Default for History {
    fn default() -> Self {
        Self {
            current: HomeDoc::default(),
            undo: VecDeque::new(),
            redo: Vec::new(),
            drag: 0,
            drag_recorded: false,
            started: false,
        }
    }
}

impl From<HomeDoc> for History {
    fn from(doc: HomeDoc) -> Self {
        Self::new(doc)
    }
}

/// Snaps a moving rectangle to the grid, to the edges and centres of other tiles within 1.5 units, and to equal gaps.
/// With `free`, or for an already-snapped rectangle, it does not jump. The same input always gives the same result.
pub fn snap(layout: &Layout, moving: &[&str], rect: Rect, free: bool) -> (Rect, Vec<Guide>) {
    if free {
        return (rect, Vec::new());
    }
    let others: Vec<&Tile> = layout
        .tiles
        .iter()
        .filter(|tile| !tile.hidden && !moving.contains(&tile.id.as_str()))
        .collect();
    let (x, mut guides) = snap_axis(rect, Axis::X, &others);
    let (y, y_guides) = snap_axis(rect, Axis::Y, &others);
    guides.extend(y_guides);
    (
        Rect {
            x,
            y,
            w: rect.w,
            h: rect.h,
        },
        guides,
    )
}

/// Finds a free spot for a new tile of `size`, preferring the top-left with a small margin.
pub fn place_free(layout: &Layout, size: Size) -> Point {
    let (cw, ch) = inferred_canvas(layout);
    let w = if size.w.is_finite() { size.w.max(0.0) } else { 0.0 };
    let h = if size.h.is_finite() { size.h.max(0.0) } else { 0.0 };
    let max = Point {
        x: (cw - w).max(0.0),
        y: (ch - h).max(0.0),
    };
    let start = Point {
        x: if PLACE_MARGIN + w <= cw { PLACE_MARGIN } else { 0.0 },
        y: if PLACE_MARGIN + h <= ch { PLACE_MARGIN } else { 0.0 },
    };
    if let Some(point) = scan(layout, Size { w, h }, start, max) {
        return point;
    }
    if (start.x > 0.0 || start.y > 0.0)
        && let Some(point) = scan(layout, Size { w, h }, Point::default(), max)
    {
        return point;
    }
    Point::default()
}

fn scan(layout: &Layout, size: Size, start: Point, max: Point) -> Option<Point> {
    if start.x > max.x || start.y > max.y {
        return None;
    }
    let steps_x = (max.x - start.x).floor() as u32;
    let steps_y = (max.y - start.y).floor() as u32;
    for iy in 0..=steps_y {
        for ix in 0..=steps_x {
            let point = Point {
                x: start.x + ix as f32,
                y: start.y + iy as f32,
            };
            let candidate = Rect {
                x: point.x,
                y: point.y,
                w: size.w,
                h: size.h,
            };
            if !layout.tiles.iter().any(|tile| overlaps(tile.rect, candidate)) {
                return Some(point);
            }
        }
    }
    None
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn inferred_canvas(layout: &Layout) -> (f32, f32) {
    let mut right = 0.0f32;
    let mut bottom = 0.0f32;
    for tile in &layout.tiles {
        if tile.rect.x.is_finite() && tile.rect.w.is_finite() {
            right = right.max(tile.rect.x + tile.rect.w);
        }
        if tile.rect.y.is_finite() && tile.rect.h.is_finite() {
            bottom = bottom.max(tile.rect.y + tile.rect.h);
        }
    }
    let (land_w, land_h) = canvas(LayoutKind::Landscape);
    let (port_w, port_h) = canvas(LayoutKind::Portrait);
    if bottom > land_h && right <= port_w {
        (port_w, port_h)
    } else if right > port_w && bottom <= land_h {
        (land_w, land_h)
    } else if bottom > right {
        (port_w, port_h)
    } else {
        (land_w, land_h)
    }
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

#[derive(Clone, Copy)]
struct Span {
    start: f32,
    size: f32,
    cross_start: f32,
    cross_size: f32,
}

impl Span {
    fn from_rect(rect: Rect, axis: Axis) -> Self {
        match axis {
            Axis::X => Self {
                start: rect.x,
                size: rect.w,
                cross_start: rect.y,
                cross_size: rect.h,
            },
            Axis::Y => Self {
                start: rect.y,
                size: rect.h,
                cross_start: rect.x,
                cross_size: rect.w,
            },
        }
    }

    fn end(self) -> f32 {
        self.start + self.size
    }

    fn cross_end(self) -> f32 {
        self.cross_start + self.cross_size
    }

    fn finite(self) -> bool {
        self.start.is_finite()
            && self.size.is_finite()
            && self.cross_start.is_finite()
            && self.cross_size.is_finite()
    }
}

struct Best {
    distance: f32,
    rank: u8,
    position: f32,
    guides: Vec<Guide>,
}

fn guide(axis: Axis, at: f32) -> Guide {
    match axis {
        Axis::X => Guide::Vertical(at),
        Axis::Y => Guide::Horizontal(at),
    }
}

fn offer(best: &mut Option<Best>, start: f32, position: f32, rank: u8, guide: Option<Guide>) {
    if !position.is_finite() {
        return;
    }
    let distance = (position - start).abs();
    match best {
        None => {
            let mut guides = Vec::new();
            if let Some(line) = guide {
                guides.push(line);
            }
            *best = Some(Best {
                distance,
                rank,
                position,
                guides,
            });
        }
        Some(found) => {
            if distance < found.distance || (distance == found.distance && rank < found.rank) {
                found.distance = distance;
                found.rank = rank;
                found.position = position;
                found.guides.clear();
                if let Some(line) = guide {
                    found.guides.push(line);
                }
            } else if distance == found.distance
                && rank == found.rank
                && position == found.position
                && let Some(line) = guide
                && !found.guides.contains(&line)
            {
                found.guides.push(line);
            }
        }
    }
}

fn snap_axis(rect: Rect, axis: Axis, others: &[&Tile]) -> (f32, Vec<Guide>) {
    let moving = Span::from_rect(rect, axis);
    if !moving.finite() {
        return (moving.start, Vec::new());
    }
    let mut best: Option<Best> = None;
    let offsets = [0.0, moving.size / 2.0, moving.size];
    for tile in others {
        let target = Span::from_rect(tile.rect, axis);
        if !target.finite() {
            continue;
        }
        let targets = [target.start, target.start + target.size / 2.0, target.end()];
        for &offset in &offsets {
            for &to in &targets {
                let position = to - offset;
                if (position - moving.start).abs() <= SNAP_RANGE {
                    offer(&mut best, moving.start, position, 0, Some(guide(axis, to)));
                }
            }
        }
    }
    offer_equal_gaps(&mut best, moving, axis, others);
    offer(&mut best, moving.start, moving.start.round(), 2, None);
    match best {
        Some(found) => (found.position, found.guides),
        None => (moving.start, Vec::new()),
    }
}

fn offer_equal_gaps(best: &mut Option<Best>, moving: Span, axis: Axis, others: &[&Tile]) {
    let mut before: Option<Span> = None;
    let mut after: Option<Span> = None;
    for tile in others {
        let target = Span::from_rect(tile.rect, axis);
        if !target.finite() || !shares_row(moving, target) {
            continue;
        }
        if target.end() <= moving.start + 0.001 {
            if before.is_none_or(|old| target.end() > old.end()) {
                before = Some(target);
            }
        } else if target.start >= moving.end() - 0.001 && after.is_none_or(|old| target.start < old.start) {
            after = Some(target);
        }
    }
    if let (Some(before), Some(after)) = (before, after) {
        let inner = after.start - before.end() - moving.size;
        if inner >= 0.0 {
            let position = before.end() + inner / 2.0;
            if (position - moving.start).abs() <= SNAP_RANGE {
                offer(best, moving.start, position, 1, Some(guide(axis, position)));
            }
        }
    }
    for (index, first) in others.iter().enumerate() {
        let a = Span::from_rect(first.rect, axis);
        if !a.finite() || !shares_row(moving, a) {
            continue;
        }
        for second in others.iter().skip(index + 1) {
            let b = Span::from_rect(second.rect, axis);
            if !b.finite() || !shares_row(moving, b) || !shares_row(a, b) {
                continue;
            }
            let (earlier, later) = if a.end() <= b.start {
                (a, b)
            } else if b.end() <= a.start {
                (b, a)
            } else {
                continue;
            };
            let gap = later.start - earlier.end();
            if gap <= 0.0 {
                continue;
            }
            let position = later.end() + gap;
            if (position - moving.start).abs() <= SNAP_RANGE {
                offer(best, moving.start, position, 1, Some(guide(axis, position)));
            }
            let position = earlier.start - gap - moving.size;
            if (position - moving.start).abs() <= SNAP_RANGE {
                offer(best, moving.start, position, 1, Some(guide(axis, position)));
            }
        }
    }
}

fn shares_row(a: Span, b: Span) -> bool {
    a.cross_start < b.cross_end() && b.cross_start < a.cross_end()
}
