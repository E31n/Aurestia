//! The stage owns placement. Living art can replace either picture independently.

mod effects;
mod fallback;
mod feedback;
mod finish;
mod living;
mod masks;
mod moving;
mod photo;
mod placement;
mod strings;
mod swap;

pub use effects::{MotionState, sprite_counts};
use living::Living;
use moving::Screen;
use photo::{Photo, Request};
use strings::Resonance;
pub use strings::{StringLine, Strings};
use swap::Slot;
pub use swap::{FADE_MS, fade};

pub(crate) use placement::fit;
pub use placement::{Lean, adjust_hero, adjust_scene, emblem_center, parallax, picture_point};

use au_contracts::engine::{HomeSlice, PlayStatus};
use au_contracts::home::{ArtRef, ArtState, EffectKind, Hero, Idle};
use au_ui_kit::cover::cover;
use au_ui_kit::{Registry, Tokens, UiCx, picture};
use gpui_kit::{
    AnyElement, App, Bounds, Div, Hsla, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels,
    Point, RenderImage, Styled as _, StyledImage as _, Window, black, canvas, div, fill, img, rgb, svg,
};
use std::rc::Rc;
use std::sync::Arc;

use crate::StageArea;
use crate::area::at;

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Decode the complete UTF-8 outfit name for both the gallery and local model lookup.
pub(crate) fn outfit_label(art: &ArtRef) -> Option<String> {
    let ArtRef::Link { url, .. } = art else {
        return None;
    };
    if !url.contains("/arkpedia-skin-assets") {
        return None;
    }
    let file = url.rsplit('/').next()?;
    let file = file.split(['?', '#']).next()?;
    let decoded = percent_decode(file)?;
    let stem = decoded
        .strip_suffix(".webp")
        .or_else(|| decoded.strip_suffix(".WEBP"))
        .unwrap_or(&decoded);
    let label = stem.trim().to_owned();
    (!label.is_empty()).then_some(label)
}

pub fn register(_: &mut Registry) {}

/// Keep the whole picture, including transparent margins, in the sign's square.
pub(crate) fn sign_picture(state: Option<&ArtState>, animate: bool) -> Option<AnyElement> {
    let ArtState::Ready { path, moving, .. } = state? else {
        return None;
    };
    let image = picture(path.clone()).size_full().object_fit(ObjectFit::Contain);
    Some(if *moving && animate {
        image.id("tile-sign").into_any_element()
    } else {
        image.into_any_element()
    })
}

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
    living: Living,
    /// The time of the moving pictures. They wait until nothing covers the window any more.
    clock: moving::Clock,
    bubble: Option<(Rc<au_theme::skin::ResolvedSkin>, Option<String>)>,
    sky: Slot,
    muse: Slot,
    strings: Resonance,
    pointer: Option<Point<Pixels>>,
    lean: Lean,
    follow: bool,
}

impl State {
    pub(crate) fn suspend(&mut self) {
        self.living = Living::default();
        self.follow = false;
        self.strings = Resonance::default();
    }

    pub(crate) fn release(&mut self, cx: &mut App) {
        self.sky.release(cx);
        self.muse.release(cx);
    }

    pub(crate) fn pointer(&mut self, at: Point<Pixels>, ui: &UiCx) -> bool {
        let previous = self.pointer.replace(at);
        let plucked = self.strings.strings.is_some()
            && previous.is_some_and(|from| self.strings.pluck(from, at, ui.engine.mono_ms()));
        plucked || (self.follow && previous != Some(at))
    }

    pub(crate) fn sample(&mut self, ui: &UiCx) -> bool {
        self.strings.strings.is_some() && self.strings.sample(ui.engine.tap().as_deref(), ui.engine.mono_ms())
    }
}

pub struct Presentation {
    pub visible: bool,
    pub reduced: bool,
    pub editing: bool,
    pub emblem: Option<Point<Pixels>>,
}

pub struct Layers {
    pub background: Div,
    pub character: Option<Div>,
    pub frost: Frost,
    pub reply: Div,
}

pub struct Frost {
    image: Option<Arc<RenderImage>>,
    bounds: Bounds<Pixels>,
    /// What lies over the scene lies over its blurred copy as well.
    shades: [Hsla; 2],
}

/// One shared, pre-blurred image. Clip to the tile's actual position during entrance too.
pub fn blurred_scene(layers: &Frost, radius: Pixels) -> Option<AnyElement> {
    let image = layers.image.clone()?;
    let (scene, shades) = (layers.bounds, layers.shades);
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
                for shade in shades {
                    if shade.a > 0. {
                        window.paint_quad(fill(bounds, shade).corner_radii(radius));
                    }
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}

fn raster(image: &Arc<RenderImage>) -> AnyElement {
    img(image.clone())
        .size_full()
        .object_fit(ObjectFit::Fill)
        .into_any_element()
}

fn character(
    slot: &Slot,
    hero: &Hero,
    area: &StageArea,
    bounds: Bounds<Pixels>,
    motion: MotionState,
    reduced: bool,
) -> Div {
    let mut group = div().absolute().inset_0();
    let draw = |photo: Option<&Photo>, previous: bool| {
        let mut bounds = bounds;
        if previous {
            let (w, h) = photo.map_or((3., 5.), |p| p.dimensions);
            let width = bounds.size.height * (w / h);
            bounds.origin.x += (bounds.size.width - width) * 0.5;
            bounds.size.width = width;
        }
        let mut layer = at(bounds, area.bounds);
        let Some(photo) = photo else {
            // Nobody stands there until the picture is here.
            return layer;
        };
        if !previous && motion.idle_active() && hero.idle != Idle::Still && !photo.masks.is_empty() {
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
            layer = layer.child(raster(&photo.image));
        }
        layer
    };
    if slot.changing() {
        let old = draw(slot.previous.as_deref(), true);
        group = group.child(slot.blend(old, "hero-out", false, reduced));
    }
    group.child(slot.blend(draw(slot.photo.as_deref(), false), "hero-in", true, reduced))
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
        reduced: reduce_motion,
        editing,
        emblem,
    } = presentation;
    let reduced = reduce_motion || editing;
    let doc = &home.doc;
    let scene = &doc.scene;
    let status = ui.engine.slices().playback.borrow().status;
    let motion = MotionState::new(visible, reduced, doc.motion.idle);
    // Also while paused. It costs nothing until the mouse moves.
    state.follow = visible && !reduced && doc.motion.pointer > 0. && scene.parallax > 0.;
    let now = ui.engine.mono_ms();
    if visible {
        state.living.update(home, ui, cx);
    } else {
        state.suspend();
    }
    // Let a healthy movie own the background without also retaining a static bitmap.
    let source = Request::new(&scene.art, &home.scene, ui, None, scene.blur, window).or_else(|| {
        state
            .living
            .sky
            .failed_scene(&home.scene)
            .then(|| Request::backdrop(scene.blur, window))
    });
    state.sky.update(source, visible, window, cx);
    // The actual aspect ratio can differ from the document, especially for
    // covers, rotated camera pictures and a previous image awaiting a swap.
    if let Some(photo) = &state.sky.photo {
        area.scene = fit(scene, area.bounds, photo.dimensions);
    }
    // From the first frame on: the pose makes the picture larger, so it must not come and go with the music.
    if state.follow {
        if state.lean.glide(area.bounds, state.pointer, now) {
            window.request_animation_frame();
        }
        parallax(area, doc, state.lean.point(area.bounds));
    }
    // Size decoders before the transient gesture so a nod never restarts a clip.
    let (sky_frame, hero_frame) = if visible {
        #[cfg(not(target_family = "wasm"))]
        let auto_rig = crate::spine::library::lookup(
            doc.hero.as_ref().map(|h| &h.art),
            &ui.engine.slices().settings.borrow(),
            cx,
        );
        let mut screen = Screen {
            now: state.clock.time(now, au_ui_kit::windows_covered(cx)),
            still: reduced,
            #[cfg(not(target_family = "wasm"))]
            rig_still: reduce_motion,
            #[cfg(not(target_family = "wasm"))]
            view: Some(window.current_view()),
            #[cfg(not(target_family = "wasm"))]
            auto_rig,
            scale: window.scale_factor(),
            cx,
        };
        let sky = state.living.sky.frame(home, false, &mut area.scene, &mut screen);
        let mut character = area.character;
        let hero = character
            .as_mut()
            .and_then(|bounds| state.living.muse.frame(home, true, bounds, &mut screen));
        if (!reduced && sky.is_some())
            || (!reduce_motion
                && hero.is_some()
                && state.living.muse.animating()
                && (!editing || state.living.muse.has_rig()))
        {
            window.request_animation_frame();
        }
        let flip = !state.living.muse.has_rig() && doc.hero.as_ref().is_some_and(|h| h.flip);
        let hero = state
            .living
            .muse
            .finish
            .apply(hero, flip, 0., window.current_view(), cx);
        if hero.is_some() {
            area.character = character;
        }
        (
            state
                .living
                .sky
                .finish
                .apply(sky, false, scene.blur, window.current_view(), cx),
            hero,
        )
    } else {
        (None, None)
    };
    // Resolve the rig first. Its permanent replacement needs neither the
    // portrait nor the idle masks. A failed pack falls back in this same pass.
    let replaced = state.living.muse.replaces_portrait();
    let source = doc.hero.as_ref().filter(|_| !replaced).and_then(|h| {
        let height = area.character.unwrap_or(area.bounds).size.height;
        Request::new(&h.art, &home.hero, ui, Some((h, height)), 0., window)
    });
    state.muse.update(source, visible && !replaced, window, cx);
    if hero_frame.is_none()
        && let Some(bounds) = &mut area.character
        && !matches!(home.hero, ArtState::Ready { moving: true, .. })
    {
        let (w, h) = state.muse.photo.as_ref().map_or((3., 5.), |photo| photo.dimensions);
        let width = bounds.size.height * (w / h);
        bounds.origin.x += (bounds.size.width - width) * 0.5;
        bounds.size.width = width;
    }
    if sky_frame.is_some() {
        state.sky.end_blend(window, cx);
    }
    if hero_frame.is_some() {
        state.muse.end_blend(window, cx);
    }
    // Never flash the theme portrait while the first frame of a rig or a character video is being prepared.
    let preparing = hero_frame.is_none() && (state.living.muse.has_rig() || state.living.muse.awaits_file(home));
    area.hero_image = if preparing {
        None
    } else if let Some(mask) = state.living.muse.rig_mask(doc.hero.as_ref().is_some_and(|h| h.flip)) {
        Some(mask)
    } else {
        hero_frame
            .clone()
            .or_else(|| state.muse.photo.as_ref().map(|p| p.image.clone()))
    };
    let rest_scene = area.scene;
    let notes = state.living.feedback.pose(area, now, reduced, window);
    let reply = div()
        .absolute()
        .inset_0()
        .text_color(Tokens::get(cx).accent)
        .child(notes)
        .children(state.bubble(area, now, reduced, window, cx));
    let frost = if let Some(frame) = &sky_frame {
        state.living.frost.poster(frame, window.current_view(), cx)
    } else {
        state.living.frost = finish::Finish::default();
        state.sky.photo.as_ref().and_then(|p| p.frost.clone())
    };
    let tokens = Tokens::get(cx);
    // The stage already paints the base colour behind this entire layer.
    let mut background = div().absolute().inset_0().overflow_hidden();
    let full = state.sky.photo.as_ref().is_some_and(|p| p.opaque) && scene.fit == au_contracts::home::Fit::Cover;
    if sky_frame.is_some() || !full || state.sky.changing() {
        let mut sky = area.bounds;
        sky.origin += area.scene.origin - rest_scene.origin;
        sky.size.height += area.scene.size.height - rest_scene.size.height;
        background = background.child(at(sky, area.bounds).child(fallback::sky(tokens)));
    }
    if sky_frame.is_none()
        && let Some(old) = &state.sky.previous
    {
        let old_bounds = fit(scene, area.bounds, old.dimensions);
        let under = at(old_bounds, area.bounds).child(raster(&old.image));
        background = if !full {
            background.child(state.sky.blend(under, "sky-out", false, reduced))
        } else {
            background.child(under)
        };
    }
    if let Some(frame) = sky_frame {
        background = background.child(at(area.scene, area.bounds).child(raster(&frame)));
    } else if let Some(photo) = &state.sky.photo {
        let layer = at(area.scene, area.bounds).child(raster(&photo.image));
        background = background.child(state.sky.blend(layer, "sky-in", true, reduced));
    }
    let veil = tokens.veil.opacity(if scene.art == ArtRef::Cover { 1. } else { 0. });
    let shades = [veil, black().opacity(scene.dim.clamp(0., 1.))];
    for shade in shades.into_iter().filter(|shade| shade.a > 0.) {
        background = background.child(div().absolute().inset_0().bg(shade));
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
    let character = doc.hero.as_ref().zip(area.character).map(|(hero, bounds)| {
        if let Some(frame) = hero_frame {
            div()
                .absolute()
                .inset_0()
                .child(at(bounds, area.bounds).child(raster(&frame)))
        } else if preparing {
            div()
        } else {
            character(&state.muse, hero, area, bounds, motion, reduced)
        }
    });
    Layers {
        reply,
        background,
        character,
        frost: Frost {
            image: frost,
            bounds: area.scene,
            shades,
        },
    }
}
