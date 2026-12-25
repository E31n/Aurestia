//! The loop remains available until a replacement has a real frame, including on failure.

use std::sync::Arc;

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtProblem, ArtState};
use au_home::react::{Cue, Showing, Stage};
use au_ui_kit::clip::Clip;
use gpui_kit::{App, Bounds, Pixels, RenderImage, Window};

type Image = Arc<RenderImage>;

#[derive(Default)]
pub(super) struct Player {
    pub stage: Stage,
    pub finish: super::finish::Finish,
    base: Option<Movie>,
    answer: Option<Movie>,
    pub problem: Option<(usize, ArtProblem)>,
}

struct Movie {
    path: String,
    cue: Option<Cue>,
    clip: Clip,
}

pub(super) struct Screen<'a> {
    pub now: u64,
    pub still: bool,
    pub window: &'a mut Window,
    pub cx: &'a mut App,
}

impl Movie {
    fn sample(
        slot: &mut Option<Self>,
        path: &str,
        cue: Option<Cue>,
        looping: bool,
        bounds: Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Result<Option<Image>, ArtProblem> {
        let side = |n: Pixels| (n.as_f32() * screen.window.scale_factor()).round() as u32;
        let size = (side(bounds.size.width), side(bounds.size.height));
        if slot.as_ref().is_some_and(|m| m.path != path || m.cue != cue) {
            *slot = None;
        }
        let movie = slot.get_or_insert_with(|| Self {
            path: path.to_owned(),
            cue,
            clip: Clip::open(path, size),
        });
        let clip = &mut movie.clip;
        clip.set_still(screen.still);
        clip.set_looping(looping);
        clip.resize(size);
        clip.start(screen.cx);
        if let Some(problem) = clip.problem() {
            return Err(problem);
        }
        if !clip.ready() {
            // The decoder refreshes the app on the first frame or error.
            return Ok(None);
        }
        let image = clip.frame(screen.now);
        if !screen.still {
            screen.window.request_animation_frame();
        }
        Ok((!clip.finished()).then_some(image))
    }
}

impl Player {
    pub fn frame(
        &mut self,
        home: &HomeSlice,
        hero: bool,
        bounds: Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Image> {
        if let Some(answer) = self.reaction(home, hero, bounds, screen) {
            return Some(answer);
        }
        let base = if hero { &home.hero } else { &home.scene };
        if let ArtState::Ready { path, moving: true, .. } = base {
            Movie::sample(&mut self.base, path, None, true, bounds, screen)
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
        bounds: Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Image> {
        // Reduced motion preserves the first frame of the regular picture.
        if screen.still {
            self.answer = None;
            if let Showing::Once(cue) = self.stage.showing() {
                self.stage.finish(cue);
            }
            return None;
        }
        // There can be at most two cues, a one-shot above a lasting clip.
        loop {
            let showing = self.stage.showing();
            let (cue, looping) = match showing {
                Showing::Loop => {
                    self.answer = None;
                    return None;
                }
                Showing::Once(cue) => (cue, false),
                Showing::Lasting(cue) => (cue, true),
            };
            let name = if hero { "hero" } else { "scene" };
            let key = format!("{name}/{}", cue.index);
            let result = match home.pictures.get(&key) {
                Some(ArtState::Ready { path, .. }) => {
                    Movie::sample(&mut self.answer, path, Some(cue), looping, bounds, screen)
                }
                Some(ArtState::Fallback { reason, .. }) => Err(*reason),
                _ => {
                    self.answer = None;
                    return None;
                }
            };
            match result {
                Ok(Some(frame)) => return Some(frame),
                Ok(None) if self.answer.as_ref().is_some_and(|m| !m.clip.finished()) => return None,
                Err(problem) => self.problem = Some((cue.index, problem)),
                Ok(None) => {}
            }
            self.answer = None;
            self.stage.finish(cue);
        }
    }
}
