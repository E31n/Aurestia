//! Window-space projections are disposable. Rendering never changes the document.
use au_contracts::home::Layout;
use au_home::edit::Guide;
use au_ui_kit::{
    Tokens,
    motion::{Preset, spring},
    t,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AccessibleAction, Context, CursorStyle, Div, Hsla, InteractiveElement as _, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, size,
};

use super::{
    At, BoxPx, Editor,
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
        let label = if self.loose {
            t!("editor.fix")
        } else {
            t!("editor.loosen")
        };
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
                        .bg(if self.loose { t.accent_ink } else { t.ink }),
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
                .bg(if self.loose { t.accent } else { t.surface_raised })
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
        let n = area.tiles.len().max(1) as f32;
        let elapsed = self.ui.engine.mono_ms().saturating_sub(editor.opened_at) as f32;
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
                let time = elapsed - 180. * p.reading_order as f32 / n;
                if time < 350. && !selected {
                    if time >= 0. {
                        let s = time / 1000.;
                        drift.y += px(4. * (-17. * s).exp() * ((11.4 * s).cos() + 1.49 * (11.4 * s).sin()));
                    }
                    window.request_animation_frame();
                }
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
                let chosen = editor.selected.contains(&p.id);
                if chosen || hover.is_some_and(|(t, _)| t.id == p.id) {
                    marks = marks.child(corners(p.bounds, view, &t, chosen));
                    if !chosen {
                        avoid.push(p.bounds);
                    }
                }
                if let Some(tile) = layout.tiles.iter().find(|t| t.id == p.id)
                    && (tile.rect.w < 11. || tile.rect.h < 11.)
                {
                    let reason = t!("editor.small");
                    marks = marks.child(
                        div()
                            .id(format!("small-{}", p.id))
                            .role(Role::Note)
                            .aria_label(reason.clone())
                            .tooltip(move |window, cx| Tooltip::new(reason.clone()).build(window, cx))
                            .absolute()
                            .top_0()
                            .left_0()
                            .size(px(8.))
                            .rounded_full()
                            .bg(t.warning),
                    );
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
        let grip = !layout.tiles.iter().any(|t| !t.hidden && t.widget == "hud-actions");
        // A tiny window can put the first widget in the corner. Leave its touch target intact.
        let corner = BoxPx {
            origin: view.origin + point(px(8.), px(8.)),
            size: size(px(44.), px(44.)),
        };
        let grip = grip && !area.tiles.iter().any(|p| p.bounds.intersects(&corner));
        layer = layer
            .child(editor.grip(grip, &t, cx))
            .children(editor.draw_chip(&avoid, cx));
        if editor.awaits_files(cx) {
            layer = layer.child(drop_hint(&t));
        }
        if editor.loose {
            layer = layer.child(editor.draw_hand(area, &self.ui, animate, window, cx));
            let elapsed = self.ui.engine.mono_ms().saturating_sub(editor.removed_at);
            if animate && elapsed < 240 && !editor.departing.is_empty() {
                let progress = elapsed as f32 / 240.;
                for (bounds, body) in &editor.departing {
                    let center = bounds.center() + (view.bottom_center() - bounds.center()) * progress;
                    let b = BoxPx::centered_at(
                        center,
                        size(
                            bounds.size.width * (1. - progress),
                            bounds.size.height * (1. - progress),
                        ),
                    );
                    if !self.tiles.values().any(|current| current == body) {
                        layer = layer.child(TileBody::at(body, b, view).overflow_hidden().opacity(1. - progress));
                    }
                }
                window.request_animation_frame();
            } else {
                editor.departing.clear();
            }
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

fn corners(b: BoxPx, view: BoxPx, t: &Tokens, selected: bool) -> Div {
    let mut marks = marks(b, if selected { t.focus } else { t.ink });
    let fold = div()
        .absolute()
        .right_0()
        .top_0()
        .size(px(12.))
        .rounded(px(3.))
        .bg(t.accent);
    marks = marks.child(fold);
    if b.size.width >= px(72.) {
        let mut dots = div()
            .absolute()
            .left((b.size.width - px(68.)) / 2.)
            .w(px(68.))
            .h(px(18.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_1()
            .bg(t.surface);
        dots = if b.bottom() + px(24.) <= view.bottom() {
            dots.top(b.size.height + px(4.))
        } else {
            dots.top(px(-22.))
        };
        for c in [t.accent, t.viz1, t.viz2, t.viz3] {
            dots = dots.child(div().size(px(10.)).rounded_full().bg(c));
        }
        marks = marks.child(dots);
    }
    marks
}
