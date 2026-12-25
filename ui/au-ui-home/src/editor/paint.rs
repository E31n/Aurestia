//! Window-space projections are disposable. Rendering never changes the document.
use au_contracts::home::{Layout, Rect};
use au_home::edit::Guide;
use au_ui_kit::{
    Tokens,
    motion::{Preset, spring},
    t,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AccessibleAction, Context, CursorStyle, Div, Hsla, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, size, text,
};

use super::{
    At, BoxPx, Edges, Editor,
    art::drop_hint,
    drag::{Source, target},
    layout, name,
};
use crate::{StageArea, TileBody, area::at, stage::Stage};

impl Editor {
    pub(super) fn near_grip(&self) -> bool {
        self.grip
            .zip(self.pointer)
            .is_some_and(|(b, p)| b.dilate(px(60.)).contains(&p))
    }

    pub(crate) fn lean(&self) -> At {
        self.drag.as_ref().map_or_else(At::default, |d| d.lean)
    }

    fn guides(&self, area: &StageArea, layout: &Layout, opacity: f32, t: &Tokens) -> Div {
        let mut lines = div().absolute().inset_0();
        let Some(d) = &self.drag else { return lines };
        let u = area.solved.unit;
        let origin = match &d.source {
            Source::Tile(id, _) => d
                .area
                .tiles
                .iter()
                .find(|p| &p.id == id)
                .and_then(|p| {
                    let r = layout.tiles.iter().find(|t| &t.id == id)?.rect;
                    Some(p.bounds.origin - point(px(r.x * u), px(r.y * u)))
                })
                .unwrap_or(area.bounds.origin),
            _ => area.bounds.origin,
        };
        lines = lines.child(self.destination(layout, origin, u, t));
        for guide in &d.guides {
            let line = match *guide {
                Guide::Vertical(x) => div()
                    .left(origin.x - self.viewport.origin.x + px(x * u))
                    .top_0()
                    .h_full()
                    .w(px(1.)),
                Guide::Horizontal(y) => div()
                    .top(origin.y - self.viewport.origin.y + px(y * u))
                    .left_0()
                    .w_full()
                    .h(px(1.)),
            };
            lines = lines.child(
                line.absolute()
                    .debug_selector(|| "editor-guide".into())
                    .bg(t.accent)
                    .opacity(opacity),
            );
        }
        if d.active && matches!(d.source, Source::Sky(_)) {
            lines = lines.child(
                at(d.band(), self.viewport)
                    .border_1()
                    .border_color(t.accent)
                    .bg(t.accent.opacity(0.12)),
            );
        }
        lines
    }

    fn destination(&self, layout: &Layout, origin: At, unit: f32, t: &Tokens) -> Div {
        let mut layer = div().absolute().inset_0();
        let Some(d) = &self.drag else { return layer };
        let view = self.viewport;
        let project = |r: Rect| BoxPx {
            origin: origin + point(px(r.x * unit), px(r.y * unit)),
            size: size(px(r.w * unit), px(r.h * unit)),
        };
        let landing = |b| at(b, view).rounded(px(8.)).bg(t.accent.opacity(0.12));
        if let Some(r) = d.card {
            layer = layer.child(landing(project(r)));
        }
        for step in &d.moves {
            if !self.selected.contains(&step.id) {
                continue;
            }
            let r = step.rect;
            if d.moving() {
                if let Some(initial) = d.area.tiles.iter().find(|p| p.id == step.id)
                    && let Some(tile) = layout.tiles.iter().find(|p| p.id == step.id)
                {
                    let mut b = initial.bounds;
                    b.origin += point(px((r.x - tile.rect.x) * unit), px((r.y - tile.rect.y) * unit));
                    layer = layer.child(landing(b));
                }
            } else {
                let label = t!("editor.size", width = r.w.round() as i32, height = r.h.round() as i32);
                let b = BoxPx {
                    origin: point(
                        (d.to.x + px(14.)).min(view.right() - px(88.)).max(view.origin.x),
                        (d.to.y + px(14.)).min(view.bottom() - px(28.)).max(view.origin.y),
                    ),
                    size: size(px(88.), px(28.)),
                };
                layer = layer.child(
                    at(b, view)
                        .debug_selector(|| "editor-size".into())
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(8.))
                        .bg(t.sheet_strong)
                        .text_size(px(13.))
                        .text_color(t.ink)
                        .child(text!(label)),
                );
            }
        }
        for gap in &d.gaps {
            layer = layer.child(
                at(project(*gap), view)
                    .debug_selector(|| "editor-gap".into())
                    .bg(t.accent.opacity(0.35)),
            );
        }
        layer
    }

    fn departures(
        &mut self,
        animate: bool,
        elapsed: u64,
        mounted: impl Fn(&gpui_kit::Entity<TileBody>) -> bool,
        window: &mut Window,
    ) -> Div {
        let mut layer = div().absolute().inset_0();
        let view = self.viewport;
        if animate && elapsed < 240 && !self.departing.is_empty() {
            let progress = elapsed as f32 / 240.;
            for (bounds, body) in &self.departing {
                let center = bounds.center() + (view.bottom_center() - bounds.center()) * progress;
                let b = BoxPx::centered_at(
                    center,
                    size(
                        bounds.size.width * (1. - progress),
                        bounds.size.height * (1. - progress),
                    ),
                );
                if !mounted(body) {
                    layer = layer.child(TileBody::at(body, b, view).overflow_hidden().opacity(1. - progress));
                }
            }
            window.request_animation_frame();
        } else {
            self.departing.clear();
        }
        layer
    }

    fn grip(&mut self, show: bool, t: &Tokens, cx: &mut Context<Stage>) -> Div {
        self.grip = None;
        if !show {
            return div();
        }
        let b = BoxPx {
            origin: self.viewport.origin + point(px(8.), px(8.)),
            size: size(px(44.), px(44.)),
        };
        self.grip = Some(b);
        let label = t!("editor.loosen");
        let page = cx.weak_entity();
        let mut dots = div().absolute().inset_0();
        for x in [16., 24.] {
            for y in [12., 20., 28.] {
                dots = dots.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .size(px(4.))
                        .rounded_full()
                        .bg(t.ink),
                );
            }
        }
        at(b, self.viewport).child(
            div()
                .size_full()
                .id("lobby-grip")
                .role(Role::Switch)
                .aria_label(label.clone())
                .aria_toggled(self.loose.into())
                .aria_keyshortcuts("E")
                .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                    let _ = page.update(cx, |s, cx| s.toggle(cx));
                })
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .cursor_pointer()
                .rounded(px(12.))
                .bg(t.surface_raised)
                .opacity(if self.near_grip() { 1. } else { 0.4 })
                .child(dots),
        )
    }
}

impl Stage {
    pub(crate) fn project(&mut self, area: &mut StageArea, animate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = &self.editor;
        let slices = self.ui.engine.slices();
        let home = slices.home.borrow().clone();
        let layout = layout(&home.doc, area.kind);
        let widgets = slices.widgets.borrow().clone();
        let u = area.solved.unit;
        for p in &mut area.tiles {
            let Some(tile) = layout.tiles.iter().find(|t| t.id == p.id) else {
                continue;
            };
            let selected = editor.selected.contains(&p.id);
            let mut rect = tile.rect;
            let mut drift = At::default();
            let mut give = At::default();
            let mut resizing = false;
            if let Some(d) = &editor.drag
                && d.active
                && let Some(step) = d.moves.iter().find(|s| s.id == p.id)
            {
                rect = step.rect;
                if selected && d.moving() {
                    if let Some(initial) = d.area.tiles.iter().find(|s| s.id == p.id) {
                        p.bounds = initial.bounds;
                    }
                    // Anchor the scale at the finger, so the lift never displaces the grab.
                    let grab = d.from - p.bounds.origin;
                    p.bounds.origin = d.to - grab * 1.02;
                    p.bounds.size.width *= 1.02;
                    p.bounds.size.height *= 1.02;
                } else {
                    drift = point(px((rect.x - tile.rect.x) * u), px((rect.y - tile.rect.y) * u));
                    if let Source::Tile(id, e) = &d.source
                        && id == &p.id
                    {
                        resizing = true;
                        p.bounds.size.width += px((rect.w - tile.rect.w) * u);
                        p.bounds.size.height += px((rect.h - tile.rect.h) * u);
                        give = d.give;
                        if e.0 < 0 {
                            drift.x -= give.x;
                        }
                        if e.1 < 0 {
                            drift.y -= give.y;
                        }
                    }
                }
            }
            if animate {
                let mut follow =
                    |key: &str, value: f32| spring(format!("loose-{}-{key}", p.id), value, Preset::Snappy, window, cx);
                // Follow the destination, not the displacement. After the engine commits,
                // the destination stays put even though the displacement returns to zero.
                let goal = p.bounds.origin + drift;
                let x = follow("x", goal.x.as_f32());
                let y = follow("y", goal.y.as_f32());
                if !selected {
                    drift = point(px(x), px(y)) - p.bounds.origin;
                }
                give = point(px(follow("w", give.x.as_f32())), px(follow("h", give.y.as_f32())));
            }
            p.bounds.origin += drift;
            p.bounds.size.width += give.x;
            p.bounds.size.height += give.y;
            if let Some(body) = self.tiles.get(&p.id) {
                let label = selected.then(|| {
                    let name = name(&widgets, tile);
                    t!(
                        "editor.position",
                        name = name.as_str(),
                        x = rect.x.round() as i32,
                        y = rect.y.round() as i32,
                        width = rect.w.round() as i32,
                        height = rect.h.round() as i32
                    )
                });
                body.update(cx, |body, cx| body.preview(p.bounds, label, resizing, cx));
            }
        }
    }

    pub(crate) fn overlay(
        &mut self,
        area: &StageArea,
        animate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = *Tokens::get(cx);
        let home = self.ui.engine.slices().home.borrow().clone();
        let layout = layout(&home.doc, area.kind);
        let editor = &mut self.editor;
        let view = editor.viewport;
        let mut layer = div().absolute().inset_0();
        let mut avoid = editor.protected(area);
        if editor.loose {
            let hover = editor.pointer.and_then(|p| target(area, p, false));
            let mut cursor = hover.map_or(CursorStyle::Arrow, |(_, edges)| edges.cursor());
            if hover.is_none() && editor.over_character(area) {
                cursor = CursorStyle::OpenHand;
            }
            if editor.drag.as_ref().is_some_and(|d| d.moving()) || editor.holds_character() {
                cursor = CursorStyle::ClosedHand;
            }
            layer = layer
                .cursor(cursor)
                .children(editor.draw_character(&home.doc, area, &t, cx));
            avoid.extend(editor.art.mirror);
            for p in &area.tiles {
                let mut marks = at(p.bounds, view).debug_selector(|| format!("editor-{}", p.id));
                if layout
                    .tiles
                    .iter()
                    .any(|tile| tile.id == p.id && (tile.rect.w < 11. || tile.rect.h < 11.))
                {
                    marks = marks.child(
                        div()
                            .id(format!("small-{}", p.id))
                            .absolute()
                            .role(Role::Note)
                            .aria_label(t!("editor.small")),
                    );
                }
                let chosen = editor.selected.contains(&p.id);
                if chosen || hover.is_some_and(|(t, _)| t.id == p.id) {
                    marks = marks.child(outline(p.bounds, &t, chosen));
                    if !chosen {
                        avoid.push(p.bounds);
                    }
                }
                layer = layer.child(marks);
            }
            let show = if editor.drag.as_ref().is_some_and(|d| !d.guides.is_empty()) {
                1_f32
            } else {
                0.
            };
            let alpha = if animate {
                spring("guide", show, Preset::Snappy, window, cx)
            } else {
                show
            };
            layer = layer.child(editor.guides(area, layout, alpha, &t));
        }
        if let Some(message) = &editor.announcement {
            layer = layer.child(
                div()
                    .id("editor-status")
                    .absolute()
                    .role(Role::Status)
                    .aria_label(message.clone()),
            );
        }
        let grip = !editor.loose && !layout.tiles.iter().any(|t| !t.hidden && t.widget == "hud-actions");
        // A tiny window can put the first widget in the corner. Leave its touch target intact.
        let corner = BoxPx {
            origin: view.origin + point(px(8.), px(8.)),
            size: size(px(44.), px(44.)),
        };
        let grip = grip && !area.tiles.iter().any(|p| p.bounds.intersects(&corner));
        let bars = editor.draw_bars(area, &home, animate, window, cx);
        avoid.extend(editor.bars.boxes());
        layer = layer
            .child(editor.grip(grip, &t, cx))
            .children(editor.draw_chip(&avoid, cx));
        if editor.awaits_files(cx) {
            layer = layer.child(drop_hint(&t));
        }
        if editor.loose {
            let elapsed = self.ui.engine.mono_ms().saturating_sub(editor.removed_at);
            layer =
                layer.child(editor.departures(animate, elapsed, |body| self.tiles.values().any(|b| b == body), window));
        }
        layer = layer.child(bars);
        if editor.loose {
            layer = layer.child(editor.draw_sheet(area, &self.ui, cx));
        }
        layer
    }
}

/// The four corners of a frame.
pub(super) fn marks(b: BoxPx, ink: Hsla) -> Div {
    let mut marks = div().absolute().inset_0();
    for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
        let left = (b.size.width - px(10.)) * x;
        let top = (b.size.height - px(10.)) * y;
        marks = marks
            .child(
                div()
                    .absolute()
                    .left(left)
                    .top(top + px(8. * y))
                    .w(px(10.))
                    .h(px(2.))
                    .bg(ink),
            )
            .child(
                div()
                    .absolute()
                    .left(left + px(8. * x))
                    .top(top)
                    .h(px(10.))
                    .w(px(2.))
                    .bg(ink),
            );
    }
    marks
}

fn outline(b: BoxPx, t: &Tokens, selected: bool) -> Div {
    let frame = at(b.dilate(px(3.)), b).rounded(px(8.));
    if !selected {
        return frame.border_1().border_color(t.ink.opacity(0.4));
    }
    let mut group = div()
        .absolute()
        .inset_0()
        .child(frame.border_2().border_color(t.accent));
    for (center, edges) in Edges::handles(b) {
        let zone = BoxPx::centered_at(center, size(px(22.), px(22.)));
        group = group.child(
            at(zone, b)
                .cursor(edges.cursor())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .size(px(10.))
                        .rounded_full()
                        .border_2()
                        .border_color(t.accent)
                        .bg(t.accent_ink),
                ),
        );
    }
    group
}
