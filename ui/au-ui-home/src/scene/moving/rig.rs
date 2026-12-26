//! Keep one skeleton across all four reactions. At most one job owns the
//! runtime, including the atlas and scratch image, at any point in time.
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use au_contracts::home::Trigger;
use gpui_kit::Task;
use image::Frame;

use super::*;
use crate::scene::finish::Surface;
use crate::spine::{Role, Runtime};

#[derive(Clone, Copy, PartialEq, Eq)]
struct Request {
    once: Option<Cue>,
    role: Role,
    height: u32,
    paused: bool,
    still: bool,
}

type Output = Result<(Runtime, Image), ArtProblem>;

#[derive(Default)]
pub(super) struct Pack {
    path: String,
    current: Option<Surface>,
    runtime: Option<Runtime>,
    pending: Option<Task<()>>,
    next: Rc<RefCell<Option<Output>>>,
    request: Option<Request>,
    last: u64,
    failed: bool,
    running: bool,
}

impl Pack {
    pub fn animating(&self) -> bool {
        self.running || self.failed
    }

    fn sample(
        &mut self,
        request: Request,
        screen: &mut Screen<'_>,
    ) -> Result<(Option<Image>, Option<Cue>), ArtProblem> {
        if self.failed {
            return Err(ArtProblem::NotAnImage);
        }
        let mut finished = None;
        if let Some(result) = self.next.take() {
            self.pending = None;
            let (runtime, image) = result?;
            if let Some(sent) = self.request {
                if !runtime.clock.playing() {
                    finished = sent.once;
                }
                if sent.still == request.still {
                    self.current = Some(Surface {
                        image,
                        app: screen.cx.to_async(),
                    });
                }
            }
            self.runtime = Some(runtime);
        }
        if request.still && self.request.is_some_and(|sent| !sent.still) {
            self.current = None;
        }
        let changed = self.request != Some(request);
        self.running = !request.still && (!request.paused || request.once.is_some());
        let due = self.running && screen.now.saturating_sub(self.last) >= 33;
        if self.pending.is_none() && (changed || due || self.current.is_none()) {
            let restart = self.request.and_then(|r| r.once) != request.once;
            self.request = Some(request);
            self.last = screen.now;
            let now = screen.now;
            let runtime = self.runtime.take();
            let path = self.path.clone();
            let next = self.next.clone();
            self.pending = Some(screen.cx.spawn(async move |cx| {
                let done = cx
                    .background_executor()
                    .spawn(async move {
                        let mut runtime = runtime
                            .or_else(|| Runtime::open(Path::new(&path)))
                            .ok_or(ArtProblem::NotAnImage)?;
                        if restart {
                            runtime.clock.start(request.role);
                        }
                        let pixels = runtime
                            .frame(request.height, now, request.paused, request.still)
                            .ok_or(ArtProblem::NotAnImage)?;
                        let image = Arc::new(RenderImage::new([Frame::new(pixels)]));
                        Ok((runtime, image))
                    })
                    .await;
                *next.borrow_mut() = Some(done);
                cx.refresh();
            }));
        }
        Ok((self.current.as_ref().map(|s| s.image.clone()), finished))
    }
}

impl Player {
    // Outer None delegates to the ordinary clip player. A pending or failed
    // pack instead falls straight through to the original portrait.
    pub(super) fn skeleton(
        &mut self,
        home: &HomeSlice,
        bounds: &mut Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Option<Image>> {
        if screen.still
            && let Showing::Once(cue) = self.stage.showing()
        {
            self.stage.finish(cue);
        }
        let (cue, once) = match self.stage.showing() {
            Showing::Once(cue) => (cue, Some(cue)),
            Showing::Lasting(cue) => (cue, None),
            Showing::Loop => {
                self.rig = None;
                return None;
            }
        };
        let reaction = home.doc.hero.as_ref()?.reactions.get(cue.index)?;
        let Some(path) = reaction.clip.as_ref().and_then(au_home::react::spine_path) else {
            self.rig = None;
            return None;
        };
        self.answer = None;
        self.idle = None;
        if self.rig.as_ref().is_some_and(|p| p.path != path) {
            self.rig = None;
        }
        let pack = self.rig.get_or_insert_with(|| Pack {
            path: path.to_owned(),
            ..Pack::default()
        });
        let request = Request {
            once,
            role: match reaction.when {
                Trigger::Hold => Role::Special,
                Trigger::Tap | Trigger::Double => Role::Touch,
                _ => Role::Idle,
            },
            height: (bounds.size.height.as_f32() * screen.scale).round() as u32,
            paused: screen.paused,
            still: screen.still,
        };
        let (frame, finished) = match pack.sample(request, screen) {
            Ok(result) => result,
            Err(reason) => {
                *pack = Pack {
                    path: path.to_owned(),
                    failed: true,
                    ..Pack::default()
                };
                self.problem = Some((cue.index, reason));
                self.stage.finish(cue);
                return Some(None);
            }
        };
        if let Some(done) = finished {
            self.stage.finish(done);
        }
        if let Some(image) = &frame {
            let size = image.size(0);
            let width = bounds.size.height * (size.width.0 as f32 / size.height.0 as f32);
            bounds.origin.x += (bounds.size.width - width) * 0.5;
            bounds.size.width = width;
        }
        Some(frame)
    }
}
