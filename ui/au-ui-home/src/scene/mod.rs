//! The stage owns placement. Living art can replace either picture independently.

mod effects;
mod fallback;
mod masks;
mod photo;
mod placement;
mod strings;
mod swap;

pub use effects::{MotionState, sprite_counts};
use photo::{Photo, Request};
use strings::Resonance;
pub use strings::{StringLine, Strings};
use swap::Slot;
pub use swap::{FADE_MS, fade};

pub(crate) use placement::fit;
pub use placement::{adjust_hero, adjust_scene, emblem_center, parallax, picture_point};

use au_contracts::engine::{HomeSlice, PlayStatus};
use au_contracts::home::{ArtRef, ArtState, EffectKind, Hero, Idle};
use au_ui_kit::cover::cover;
use au_ui_kit::{Registry, Tokens, UiCx, picture};
use gpui_kit::{
    AnyElement, App, Bounds, Div, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels, Point,
    RenderImage, Styled as _, StyledImage as _, Window, canvas, div, img, rgb, svg,
};
use std::sync::Arc;

use crate::StageArea;
use crate::area::at;

pub fn register(_: &mut Registry) {}

pub(crate) fn art(
    state: Option<&ArtState>,
    source: &ArtRef,
    bounds: Bounds<Pixels>,
    ui: &UiCx,
    id: &'static str,
    animate: bool,
) -> Option<AnyElement> {
    if let Some(ArtState::Ready { path, moving, .. }) = state {
        let image = picture(path.clone()).size_full().object_fit(ObjectFit::Cover);
        return Some(if *moving && animate {
            image.id(id).into_any_element()
        } else {
            image.into_any_element()
        });
    }
    if matches!(source, ArtRef::Cover) {
        let track = ui.engine.slices().playback.borrow();
        let id = track.track.as_ref().and_then(|track| track.cover);
        let side = bounds.size.width.max(bounds.size.height);
        return Some(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(div().flex_shrink_0().size(side).child(cover(id, side)))
                .into_any_element(),
        );
    }
    None
}

pub(crate) fn hero_hit(
    bounds: Bounds<Pixels>,
    at: gpui_kit::Point<Pixels>,
    image: Option<&gpui_kit::RenderImage>,
) -> bool {
    let Some(p) = picture_point(bounds, at, false) else {
        return false;
    };
    let Some(image) = image else { return true };
    let size = image.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    let x = ((p.x * w as f32) as usize).min(w.saturating_sub(1));
    let y = ((p.y * h as f32) as usize).min(h.saturating_sub(1));
    image
        .as_bytes(0)
        .and_then(|data| data.get((y * w + x) * 4 + 3))
        .is_some_and(|a| *a > 8)
}

#[derive(Default)]
pub struct State {
    sky: Slot,
    muse: Slot,
    strings: Resonance,
    pointer: Option<Point<Pixels>>,
    follow: bool,
}

impl State {
    pub(crate) fn suspend(&mut self) {
        self.follow = false;
        self.strings = Resonance::default();
    }

    pub(crate) fn release(&mut self, cx: &mut App) {
        self.sky.release(cx);
        self.muse.release(cx);
    }

    pub(crate) fn pointer(&mut self, at: Point<Pixels>, ui: &UiCx) -> bool {
        let previous = self.pointer.replace(at);
        let plucked = previous.is_some_and(|from| self.strings.pluck(from, at, ui.engine.mono_ms()));
        plucked || (self.follow && previous != Some(at))
    }

    pub(crate) fn sample(&mut self, ui: &UiCx) -> bool {
        self.strings.strings.is_some() && self.strings.sample(ui.engine.tap().as_deref(), ui.engine.mono_ms())
    }
}

pub struct Presentation {
    pub visible: bool,
    pub reduced: bool,
    pub emblem: Option<Point<Pixels>>,
}

pub struct Layers {
    pub background: Div,
    pub character: Option<Div>,
    pub frost: Frost,
}

pub struct Frost {
    image: Option<Arc<RenderImage>>,
    bounds: Bounds<Pixels>,
}

/// One shared, pre-blurred image. Clip to the tile's actual position during entrance too.
pub fn blurred_scene(layers: &Frost, radius: Pixels) -> Option<AnyElement> {
    let image = layers.image.clone()?;
    let scene = layers.bounds;
    Some(
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if window
                    .paint_image(bounds, scene, radius.into(), image, 0, false)
                    .is_err()
                {
                    tracing::debug!("could not draw a frosted scene");
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}

fn raster(photo: &Photo, id: &'static str, animate: bool) -> AnyElement {
    let image = img(photo.image.clone()).size_full().object_fit(ObjectFit::Fill);
    if animate && photo.image.frame_count() > 1 {
        image.id(id).into_any_element()
    } else {
        image.into_any_element()
    }
}

fn character(
    slot: &Slot,
    hero: &Hero,
    area: &StageArea,
    bounds: Bounds<Pixels>,
    motion: MotionState,
    reduced: bool,
    tokens: &Tokens,
) -> Div {
    let mut group = div().absolute().inset_0();
    let draw = |photo: Option<&Photo>, moving: bool| {
        let (w, h) = photo.map_or((3., 5.), |p| p.dimensions);
        let mut bounds = bounds;
        let width = bounds.size.height * (w / h);
        bounds.origin.x += (bounds.size.width - width) * 0.5;
        bounds.size.width = width;
        let mut layer = at(bounds, area.bounds);
        let Some(photo) = photo else {
            return layer.child(fallback::muse(bounds, hero, motion, tokens));
        };
        if moving && hero.idle != Idle::Still && !photo.masks.is_empty() {
            // The already-mirrored alpha planes all share a pivot at the feet.
            let (mut planes, timing) = fallback::slot(bounds, hero, false, motion);
            for mask in &photo.masks {
                planes = planes.child(
                    svg()
                        .absolute()
                        .inset_0()
                        .size_full()
                        .data(mask.data.as_bytes())
                        .text_color(rgb(mask.color))
                        .with_timed_transformation(timing),
                );
            }
            layer = layer.child(planes);
        } else {
            layer = layer.child(raster(photo, "hero-loop", moving));
        }
        layer
    };
    if slot.changing() {
        let old = draw(slot.previous.as_deref(), false);
        group = group.child(slot.blend(old, "hero-out", false, reduced));
    }
    let live = motion.idle_active();
    group.child(slot.blend(draw(slot.photo.as_deref(), live), "hero-in", true, reduced))
}

/// Supply a fresh rest pose. This updates the image bounds in place for the editor and input.
pub fn layer(
    home: &HomeSlice,
    area: &mut StageArea,
    ui: &UiCx,
    state: &mut State,
    presentation: Presentation,
    window: &mut Window,
    cx: &mut App,
) -> Layers {
    let Presentation {
        visible,
        reduced,
        emblem,
    } = presentation;
    let doc = &home.doc;
    let scene = &doc.scene;
    let status = ui.engine.slices().playback.borrow().status;
    let awake = matches!(status, PlayStatus::Playing | PlayStatus::Idle);
    let motion = MotionState::new(visible, reduced, awake, doc.motion.idle);
    state.follow = visible && !reduced && awake && doc.motion.pointer > 0.;
    let source = Request::new(&scene.art, &home.scene, ui, None, scene.blur);
    state.sky.update(source, visible, window, cx);
    let source = doc
        .hero
        .as_ref()
        .and_then(|h| Request::new(&h.art, &home.hero, ui, Some((h.flip, h.idle)), 0.));
    state.muse.update(source, visible, window, cx);
    // The actual aspect ratio can differ from the document, especially for
    // covers, rotated camera pictures and a previous image awaiting a swap.
    if let Some(photo) = &state.sky.photo {
        area.scene = fit(scene, area.bounds, photo.dimensions);
    }
    if let Some(bounds) = &mut area.character {
        let (w, h) = state.muse.photo.as_ref().map_or((3., 5.), |photo| photo.dimensions);
        let width = bounds.size.height * (w / h);
        bounds.origin.x += (bounds.size.width - width) * 0.5;
        bounds.size.width = width;
    }
    if state.follow {
        let pointer = state.pointer.unwrap_or_else(|| area.bounds.center());
        parallax(area, doc, pointer);
    }
    area.hero_image = state.muse.photo.as_ref().map(|p| p.image.clone());
    let tokens = Tokens::get(cx);
    let mut background = div().absolute().inset_0().overflow_hidden().bg(tokens.background);
    let full = state.sky.photo.as_ref().is_some_and(|p| p.opaque) && scene.fit == au_contracts::home::Fit::Cover;
    if !full || state.sky.changing() {
        background = background.child(fallback::sky(area.bounds, tokens));
    }
    if let Some(old) = &state.sky.previous {
        let old_bounds = fit(scene, area.bounds, old.dimensions);
        let under = at(old_bounds, area.bounds).child(raster(old, "sky-old", false));
        background = if !full {
            background.child(state.sky.blend(under, "sky-out", false, reduced))
        } else {
            background.child(under)
        };
    }
    if let Some(photo) = &state.sky.photo {
        let layer = at(area.scene, area.bounds).child(raster(photo, "sky-loop", motion.idle_active()));
        background = background.child(state.sky.blend(layer, "sky-in", true, reduced));
    }
    if scene.art == ArtRef::Cover {
        background = background.child(div().absolute().inset_0().bg(tokens.veil));
    }
    if scene.dim > 0. {
        background = background.child(div().absolute().inset_0().bg(rgb(0)).opacity(scene.dim.clamp(0., 1.)));
    }
    background = background.child(effects::particles(&scene.effects, area.bounds.size, motion, tokens));
    let amount = scene
        .effects
        .iter()
        .filter(|e| e.effect == EffectKind::Strings)
        .map(|e| e.amount)
        .fold(0., f32::max)
        .clamp(0., 1.);
    let strings = emblem.filter(|_| amount > 0.).map(|end| Strings::new(area.bounds, end));
    if status == PlayStatus::Playing && motion.active(EffectKind::Strings) && strings.is_some() {
        state.strings.strings = strings;
        state.sample(ui);
    } else {
        state.strings = Resonance::default();
    }
    if let Some(strings) = strings {
        background = background.child(state.strings.draw(
            area.bounds,
            strings,
            ui.engine.mono_ms(),
            doc.motion.beat,
            tokens.accent.opacity(amount),
        ));
    }
    let character = doc
        .hero
        .as_ref()
        .zip(area.character)
        .map(|(hero, bounds)| character(&state.muse, hero, area, bounds, motion, reduced, tokens));
    Layers {
        background,
        character,
        frost: Frost {
            image: state.sky.photo.as_ref().and_then(|p| p.frost.clone()),
            bounds: area.scene,
        },
    }
}
