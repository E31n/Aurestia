//! The loop remains available until a replacement has a real frame, including on failure.

use std::sync::Arc;

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtProblem, ArtRef, ArtState};
use au_home::react::{Cue, Showing, Stage};
use au_ui_kit::clip::Clip;
use gpui_kit::{App, Bounds, Pixels, RenderImage};

#[cfg(not(target_family = "wasm"))]
mod rig;
#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

type Image = Arc<RenderImage>;

#[derive(Default)]
pub(super) struct Player {
    pub stage: Stage,
    pub finish: super::finish::Finish,
    base: Option<Movie>,
    idle: Option<Movie>,
    answer: Option<Movie>,
    #[cfg(not(target_family = "wasm"))]
    rig: Option<rig::Pack>,
    pub problem: Option<(usize, ArtProblem)>,
}

struct Movie {
    path: String,
    cue: Option<Cue>,
    clip: Clip,
    clock: Clock,
}

/// A covered loop must not hurry through all its missed frames on the way back.
#[derive(Default)]
pub(super) struct Clock {
    covered: Option<u64>,
    skipped: u64,
}

impl Clock {
    fn cover(&mut self, now: u64) {
        self.covered.get_or_insert(now);
    }

    /// The time goes on from where it was when `waits` ends.
    pub fn time(&mut self, now: u64, waits: bool) -> u64 {
        let time = self.resume(now);
        if waits {
            self.cover(now);
        }
        time
    }

    fn resume(&mut self, now: u64) -> u64 {
        if let Some(start) = self.covered.take() {
            self.skipped = self.skipped.saturating_add(now.saturating_sub(start));
        }
        now.saturating_sub(self.skipped)
    }
}

pub(super) struct Screen<'a> {
    pub now: u64,
    pub still: bool,
    #[cfg(not(target_family = "wasm"))]
    pub rig_still: bool,
    #[cfg(not(target_family = "wasm"))]
    pub view: Option<gpui_kit::EntityId>,
    #[cfg(not(target_family = "wasm"))]
    pub auto_rig: Option<String>,
    pub scale: f32,
    pub cx: &'a mut App,
}

// Both the idle loop and an interrupting clip can have a 16 MiB WebP
// canvas. Bound each decoded frame to 4 MiB so both queues can advance
// inside the shared 64 MiB clip budget, including on high-DPI displays.
const MOST_PIXELS: f64 = 1_048_576.;

fn reaction_size((w, h): (u32, u32), source: (u32, u32)) -> (u32, u32) {
    let pixels = |(w, h)| f64::from(w) * f64::from(h);
    // The decoder picks the nearest pixel when it scales, and the renderer blends.
    // Keep a clip at its own size unless it is much larger or smaller than shown.
    if (1.0..=MOST_PIXELS).contains(&pixels(source)) && source.1 <= h * 2 && h <= source.1 * 2 {
        return source;
    }
    let scale = (MOST_PIXELS / pixels((w, h)).max(1.)).sqrt().min(1.);
    let side = |n| ((f64::from(n) * scale) as u32).max(1);
    (side(w), side(h))
}

impl Movie {
    fn sample(
        slot: &mut Option<Self>,
        path: &str,
        cue: Option<Cue>,
        looping: bool,
        bounds: Bounds<Pixels>,
        source: (u32, u32),
        screen: &mut Screen<'_>,
    ) -> Result<Option<Image>, ArtProblem> {
        let side = |n: Pixels| (n.as_f32() * screen.scale).round() as u32;
        let (w, h) = (side(bounds.size.width), side(bounds.size.height));
        let size = if cue.is_some() {
            reaction_size((w, h), source)
        } else {
            (w, h)
        };
        // Playing and Paused may select the same idle file. Only a one-shot
        // needs to start over when the same file is triggered again.
        if slot
            .as_ref()
            .is_some_and(|m| m.path != path || (!looping && m.cue != cue))
        {
            *slot = None;
        }
        let movie = slot.get_or_insert_with(|| Self {
            path: path.to_owned(),
            cue,
            clip: Clip::open(path, size),
            clock: Clock::default(),
        });
        movie.cue = cue;
        let clip = &mut movie.clip;
        // What plays already stops where it is, so entering and leaving the editor neither jumps nor flickers.
        let held = screen.still && clip.ready();
        if !held {
            clip.set_still(screen.still);
        }
        clip.set_looping(looping);
        // Resizing a decoder rewinds it. Let a short response finish at the
        // resolution it started at, even during a sidebar transition.
        if looping {
            clip.resize(size);
        }
        clip.start(screen.cx);
        if let Some(problem) = clip.problem() {
            return Err(problem);
        }
        if !clip.ready() {
            // The decoder refreshes the app on the first frame or error.
            return Ok(None);
        }
        let image = clip.frame(movie.clock.time(screen.now, held));
        Ok((!clip.finished()).then_some(image))
    }
}

impl Player {
    pub fn failed_scene(&self, art: &ArtState) -> bool {
        matches!(art, ArtState::Ready { path, moving: true, .. }
            if self.base.as_ref().is_some_and(|movie| movie.path == *path && movie.clip.problem().is_some()))
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn trigger_rig(&mut self, special: bool) -> bool {
        self.rig.as_mut().is_some_and(|pack| {
            pack.trigger(if special {
                crate::spine::Role::Special
            } else {
                crate::spine::Role::Touch
            })
        })
    }

    pub fn rig_mask(&self, _flip: bool) -> Option<Image> {
        #[cfg(not(target_family = "wasm"))]
        return Some(self.rig.as_ref()?.hit.as_ref()?[usize::from(_flip)].clone());
        #[cfg(target_family = "wasm")]
        None
    }

    pub fn has_rig(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        return self.rig.as_ref().is_some_and(rig::Pack::available);
        #[cfg(target_family = "wasm")]
        false
    }

    pub fn replaces_portrait(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        return self.rig.as_ref().is_some_and(rig::Pack::replaces_portrait);
        #[cfg(target_family = "wasm")]
        false
    }

    /// Whether a video from the user's own files takes the place of the portrait as soon as it is open.
    pub fn awaits_file(&self, home: &HomeSlice) -> bool {
        let Some(cue) = self.stage.lasting() else { return false };
        let reactions = home.doc.hero.as_ref().map_or(&[][..], |hero| &hero.reactions);
        reactions
            .get(cue.index)
            .is_some_and(|reaction| matches!(reaction.clip, Some(ArtRef::File { .. })))
            && matches!(
                home.pictures.get(&format!("hero/{}", cue.index)),
                Some(ArtState::Loading { .. } | ArtState::Ready { .. })
            )
    }

    pub fn animating(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        if let Some(pack) = &self.rig {
            return pack.animating();
        }
        true
    }

    pub fn frame(
        &mut self,
        home: &HomeSlice,
        hero: bool,
        bounds: &mut Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Image> {
        if let Some(answer) = self.reaction(home, hero, bounds, screen) {
            if let Some(base) = &mut self.base {
                base.clock.cover(screen.now);
            }
            return Some(answer);
        }
        if hero && self.has_rig() {
            return None;
        }
        let base = if hero { &home.hero } else { &home.scene };
        if let ArtState::Ready { path, moving: true, .. } = base {
            Movie::sample(&mut self.base, path, None, true, *bounds, (0, 0), screen)
                .ok()
                .flatten()
        } else {
            self.base = None;
            None
        }
    }

    fn reaction(
        &mut self,
        home: &HomeSlice,
        hero: bool,
        bounds: &mut Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Image> {
        #[cfg(not(target_family = "wasm"))]
        if hero && let Some(frame) = self.skeleton(home, bounds, screen) {
            return frame;
        }
        // Nothing moves with reduced motion or in the editor. It is still the same character, so its idle loop
        // stands on one frame instead of giving way to the picture of the theme.
        if screen.still {
            self.answer = None;
            if let Showing::Once(cue) = self.stage.showing() {
                self.stage.finish(cue);
            }
            let Some(cue) = self.stage.lasting() else {
                self.idle = None;
                return None;
            };
            return self.sample(home, hero, cue, true, bounds, screen);
        }
        if let Showing::Once(cue) = self.stage.showing() {
            if let Some(frame) = self.sample(home, hero, cue, false, bounds, screen) {
                // An intro starts before the idle loop has loaded. Have the loop
                // ready so that the still picture does not flash between them.
                if self.idle.is_none()
                    && let Some(next) = self.stage.lasting()
                {
                    self.sample(home, hero, next, true, &mut bounds.clone(), screen);
                }
                if let Some(idle) = &mut self.idle {
                    idle.clock.cover(screen.now);
                }
                return Some(frame);
            }
        } else {
            self.answer = None;
        }
        // A completed or failed response exposes the current lasting cue
        // immediately. During loading, keep showing the previous idle loop.
        let cue = match self.stage.showing() {
            Showing::Loop => {
                self.idle = None;
                return None;
            }
            Showing::Lasting(cue) => cue,
            Showing::Once(_) => self.idle.as_ref()?.cue?,
        };
        self.sample(home, hero, cue, true, bounds, screen)
    }

    fn sample(
        &mut self,
        home: &HomeSlice,
        hero: bool,
        cue: Cue,
        looping: bool,
        bounds: &mut Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Image> {
        let slot = if looping { &mut self.idle } else { &mut self.answer };
        let name = if hero { "hero" } else { "scene" };
        let key = format!("{name}/{}", cue.index);
        let mut area = *bounds;
        let result = match home.pictures.get(&key) {
            Some(ArtState::Ready {
                path, width, height, ..
            }) => {
                // A character clip can have a different canvas from its still.
                // Keep the feet anchored and hit-test only what is shown.
                if hero && *width > 0 && *height > 0 {
                    let wide = area.size.height * (*width as f32 / *height as f32);
                    area.origin.x += (area.size.width - wide) * 0.5;
                    area.size.width = wide;
                }
                Movie::sample(slot, path, Some(cue), looping, area, (*width, *height), screen)
            }
            Some(ArtState::Fallback { reason, .. }) => Err(*reason),
            _ => {
                *slot = None;
                return None;
            }
        };
        match result {
            Ok(Some(frame)) => {
                *bounds = area;
                return Some(frame);
            }
            Ok(None) if slot.as_ref().is_some_and(|m| !m.clip.finished()) => return None,
            Err(problem) => self.problem = Some((cue.index, problem)),
            Ok(None) => {}
        }
        *slot = None;
        self.stage.finish(cue);
        None
    }
}
