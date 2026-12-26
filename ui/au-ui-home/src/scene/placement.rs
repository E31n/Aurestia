//! The editor uses the unshifted StageArea captured at pointer-down. All points are window pixels.

use au_contracts::home::{Fit, Hero, HomeDoc, Point, Scene};
use gpui_kit::{Bounds, Pixels, Point as Position, point, px, size};

use crate::StageArea;

type At = Position<Pixels>;
type BoxPx = Bounds<Pixels>;

pub(crate) fn fit(scene: &Scene, bounds: BoxPx, (iw, ih): (f32, f32)) -> BoxPx {
    let (w, h) = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
    let scale = match scene.fit {
        Fit::Contain => (w / iw).min(h / ih) * scene.scale.clamp(0.05, 16.),
        _ => (w / iw).max(h / ih) * scene.scale.clamp(1., 16.),
    };
    let (sw, sh) = (iw * scale, ih * scale);
    Bounds {
        origin: bounds.origin + point(px((w - sw) * scene.focal.x), px((h - sh) * scene.focal.y)),
        size: size(px(sw), px(sh)),
    }
}

/// Map a touch to the original art, including the mirroring of a flipped character.
pub fn picture_point(bounds: BoxPx, at: At, flip: bool) -> Option<Point> {
    au_home::react::picture_point(
        au_contracts::home::Rect {
            x: bounds.origin.x.as_f32(),
            y: bounds.origin.y.as_f32(),
            w: bounds.size.width.as_f32(),
            h: bounds.size.height.as_f32(),
        },
        flip,
        Point {
            x: at.x.as_f32(),
            y: at.y.as_f32(),
        },
    )
}

/// Drag and zoom in one edit. A factor of one pans only. On a perfectly fitted
/// axis the focal coordinate has no effect, so keep it for the next resize.
pub fn adjust_scene(scene: &Scene, area: &StageArea, start: At, end: At, factor: f32) -> Scene {
    let mut next = scene.clone();
    let min = if scene.fit == Fit::Contain { 0.05 } else { 1. };
    let scale = scene.scale.clamp(min, 16.);
    next.scale = (scale * factor).clamp(min, 16.);
    let ratio = next.scale / scale;
    let offset = end - area.bounds.origin - (start - area.scene.origin) * ratio;
    let focal = |offset: Pixels, space: Pixels, old: f32| {
        if space.abs() < px(0.001) {
            old
        } else {
            (offset / space).clamp(0., 1.)
        }
    };
    let free = area.bounds.size - area.scene.size.map(|v| v * ratio);
    next.focal.x = focal(offset.x, free.width, scene.focal.x);
    next.focal.y = focal(offset.y, free.height, scene.focal.y);
    next
}

/// Resize around the grabbed point, then express the new feet in fractions of the stage.
pub fn adjust_hero(hero: &Hero, area: &StageArea, start: At, end: At, factor: f32) -> Hero {
    let mut next = hero.clone();
    let view = area.bounds;
    if view.is_empty() {
        return next;
    }
    let height = hero.height.clamp(0.05, 16.);
    next.height = (height * factor).clamp(0.05, 16.);
    let feet = view.origin + point(view.size.width * hero.anchor.x, view.size.height * hero.anchor.y);
    let offset = end - view.origin + (feet - start) * (next.height / height);
    next.anchor.x = (offset.x / view.size.width).clamp(0., 1.);
    next.anchor.y = (offset.y / view.size.height).clamp(0., au_home::doc::MAX_FEET);
    next
}

/// How long the picture takes to come most of the way to the pointer.
const GLIDE_MS: f32 = 130.;

/// How far the scene leans towards the pointer: 0 is straight on, 1 the edge of the stage. It glides there, so
/// neither the first touch of the mouse nor a pause makes the picture jump.
#[derive(Default)]
pub struct Lean {
    now: (f32, f32),
    last_ms: Option<u64>,
}

impl Lean {
    /// One step towards the pointer, or back to the middle without one. Says whether it is still on its way.
    pub fn glide(&mut self, view: BoxPx, pointer: Option<At>, now_ms: u64) -> bool {
        let axis = |d: Pixels, span: Pixels| {
            if span > px(0.) {
                (2. * (d / span)).clamp(-1., 1.)
            } else {
                0.
            }
        };
        let to = pointer.map_or((0., 0.), |at| {
            let v = at - view.center();
            (axis(v.x, view.size.width), axis(v.y, view.size.height))
        });
        let left = (to.0 - self.now.0, to.1 - self.now.1);
        if left.0.abs().max(left.1.abs()) < 0.002 {
            self.now = to;
            self.last_ms = None;
            return false;
        }
        // The first step after a rest counts as one frame, however long the rest was.
        let passed = self.last_ms.map_or(16, |last| now_ms.saturating_sub(last).min(50)) as f32;
        self.last_ms = Some(now_ms);
        let share = 1. - (-passed / GLIDE_MS).exp();
        self.now.0 += left.0 * share;
        self.now.1 += left.1 * share;
        true
    }

    /// The point of the stage the scene looks at now.
    pub fn point(&self, view: BoxPx) -> At {
        view.center() + point(view.size.width * 0.5 * self.now.0, view.size.height * 0.5 * self.now.1)
    }
}

/// Apply once to the rest pose. Keep the document, tile placements and the solver untouched.
pub fn parallax(area: &mut StageArea, doc: &HomeDoc, pointer: At) {
    let view = area.bounds;
    if view.is_empty() {
        return;
    }
    let v = pointer - view.center();
    let axis = |d: Pixels, span: Pixels| (2. * (d / span)).clamp(-1., 1.);
    let reach = view.size.width.min(view.size.height) * doc.motion.pointer.clamp(0., 1.);
    let shift = |distance: Pixels| {
        point(
            distance * axis(v.x, view.size.width),
            distance * axis(v.y, view.size.height),
        )
    };
    let margin = reach * doc.scene.parallax.clamp(0., 0.25);
    let scene = &mut area.scene;
    if margin > px(0.) && !scene.is_empty() {
        if doc.scene.fit == Fit::Contain {
            scene.origin += shift(margin);
        } else {
            // Reserve travel on the fitted axis as well. Clamp against the actual crop
            // so that a focal point on the boundary never reveals the backing layer.
            let scale = ((view.size.width + margin * 2.2) / scene.size.width)
                .max((view.size.height + margin * 2.2) / scene.size.height)
                .max(1.);
            let extra = scene.size.map(|v| v * (scale - 1.));
            scene.size *= scale;
            let d = shift(margin);
            let move_axis = |origin: Pixels, space: Pixels, span: Pixels, extra: Pixels, delta: Pixels, focal: f32| {
                let pos = origin - (margin * 1.1).min(extra * 0.5) + delta;
                // At the very edge the marked pixel takes precedence over movement.
                let mark = span * focal.clamp(0., 1.);
                let low = space.max(-mark);
                let high = px(0.).min(space + (span - mark));
                pos.clamp(low, high.max(low))
            };
            let offset = scene.origin - view.origin;
            let free = view.size - scene.size;
            scene.origin = view.origin
                + point(
                    move_axis(
                        offset.x,
                        free.width,
                        scene.size.width,
                        extra.width,
                        d.x,
                        doc.scene.focal.x,
                    ),
                    move_axis(
                        offset.y,
                        free.height,
                        scene.size.height,
                        extra.height,
                        d.y,
                        doc.scene.focal.y,
                    ),
                );
        }
    }
    if let (Some(hero), Some(bounds)) = (&doc.hero, &mut area.character) {
        bounds.origin += shift(reach * hero.parallax.clamp(0., 0.25));
    }
}

pub fn emblem_center(tile: BoxPx, pad: Pixels, has_emblem: bool) -> At {
    let inner = tile.size - size(pad * 2., pad * 2.);
    let sign = inner.height.min(inner.width / 3.);
    if !has_emblem || sign <= px(0.) {
        return tile.center();
    }
    point(tile.right() - pad - sign * 0.5, tile.center().y)
}
