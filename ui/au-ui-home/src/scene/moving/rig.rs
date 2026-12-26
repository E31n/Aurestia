//! Keep one skeleton across all four reactions. At most one job owns the
//! runtime, including the atlas and renderer, at any point in time.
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
enum Once {
    Cue(Cue),
    Auto(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Request {
    once: Option<Once>,
    role: Role,
    height: u32,
    still: bool,
    flip: bool,
}

type Output = Result<(Runtime, Option<Image>), ArtProblem>;

#[derive(Default)]
pub(super) struct Pack {
    path: String,
    current: Option<Surface>,
    pub(super) hit: Option<[Image; 2]>,
    runtime: Option<Runtime>,
    pending: Option<Task<()>>,
    wake: Option<Task<()>>,
    next: Rc<RefCell<Option<Output>>>,
    request: Option<Request>,
    last: u64,
    failed: bool,
    replaces_portrait: bool,
    missed: u8,
    running: bool,
    auto_serial: u64,
    auto_once: Option<(u64, Role)>,
}

impl Pack {
    pub fn available(&self) -> bool {
        !self.failed
    }

    pub fn replaces_portrait(&self) -> bool {
        self.replaces_portrait
    }

    pub fn animating(&self) -> bool {
        self.running
    }

    pub fn trigger(&mut self, role: Role) -> bool {
        if self.failed {
            return false;
        }
        // Consume repeats without restarting a cue or cutting a hold short.
        if self
            .auto_once
            .is_some_and(|(_, active)| active == role || active == Role::Special)
        {
            return true;
        }
        self.auto_serial = self.auto_serial.wrapping_add(1);
        self.auto_once = Some((self.auto_serial, role));
        true
    }

    fn sample(
        &mut self,
        request: Request,
        screen: &mut Screen<'_>,
    ) -> Result<(Option<Image>, Option<Once>), ArtProblem> {
        if self.failed {
            return Err(ArtProblem::NotAnImage);
        }
        let mut finished = None;
        if let Some(result) = self.next.take() {
            self.pending = None;
            let (mut runtime, image) = result?;
            if let Some(mask) = runtime.hit.take() {
                let flipped = image::imageops::flip_horizontal(&mask);
                self.hit = Some([mask, flipped].map(|p| Arc::new(RenderImage::new([Frame::new(p)]))));
            }
            if let Some(sent) = self.request {
                if !runtime.clock.playing() {
                    finished = sent.once;
                }
                if sent.still == request.still && sent.flip == request.flip {
                    if let Some(image) = image {
                        self.missed = 0;
                        self.current = Some(Surface {
                            image,
                            app: screen.cx.to_async(),
                        });
                    } else if self.current.is_some() && self.missed < 30 && !request.still {
                        // A single undrawable pose must not end the entire idle loop.
                        self.missed += 1;
                    } else {
                        return Err(ArtProblem::NotAnImage);
                    }
                }
            }
            self.runtime = Some(runtime);
        }
        let changed = self.request != Some(request);
        let remaining = 33_u64.saturating_sub(screen.now.saturating_sub(self.last));
        let due = !request.still && remaining == 0;
        if self.pending.is_none() && (changed || due || self.current.is_none()) {
            let restart = self.request.and_then(|r| r.once) != request.once;
            self.request = Some(request);
            self.last = screen.now;
            let now = screen.now;
            let runtime = self.runtime.take();
            let path = self.path.clone();
            let next = self.next.clone();
            let view = screen.view;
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
                        let image = runtime
                            .frame(request.height, now, false, request.still)
                            .map(|pixels| display_image(pixels, request.flip));
                        Ok((runtime, image))
                    })
                    .await;
                *next.borrow_mut() = Some(done);
                // Only the lobby consumes this image. Refreshing the whole app
                // here re-rendered every open window at the rig frame rate.
                if let Some(view) = view {
                    cx.update(|cx| cx.notify(view));
                }
            }));
        }
        // A worker wakes the view when a new frame is ready. Between frames,
        // schedule one wake at the next deadline instead of polling every vsync.
        // Dropping the pack on suspension cancels both tasks.
        self.running = !request.still && screen.view.is_none();
        if request.still || self.pending.is_some() {
            self.wake = None;
        } else if let Some(view) = screen.view
            && self.wake.as_ref().is_none_or(Task::is_ready)
        {
            self.wake = Some(screen.cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(remaining))
                    .await;
                cx.update(|cx| cx.notify(view));
            }));
        }
        Ok((self.current.as_ref().map(|s| s.image.clone()), finished))
    }
}

// Mirror while the worker still owns the pixels. The general clip filter
// needs a full copy because its source frame is already shared.
fn display_image(mut pixels: image::RgbaImage, flip: bool) -> Image {
    if flip {
        image::imageops::flip_horizontal_in_place(&mut pixels);
    }
    Arc::new(RenderImage::new([Frame::new(pixels)]))
}

impl Player {
    // Outer None delegates to the ordinary clip player. Only a failed pack
    // should allow the original portrait to replace the animated character.
    pub(super) fn skeleton(
        &mut self,
        home: &HomeSlice,
        bounds: &mut Bounds<Pixels>,
        screen: &mut Screen<'_>,
    ) -> Option<Option<Image>> {
        if screen.rig_still
            && let Showing::Once(cue) = self.stage.showing()
        {
            self.stage.finish(cue);
        }
        let explicit = match self.stage.showing() {
            Showing::Once(cue) => Some((cue, Some(cue))),
            Showing::Lasting(cue) => Some((cue, None)),
            Showing::Loop => None,
        };
        let mut cue_error = None;
        let (path, mut once, mut role) = if let Some((cue, once)) = explicit {
            let reaction = home.doc.hero.as_ref()?.reactions.get(cue.index)?;
            let Some(path) = reaction.clip.as_ref().and_then(au_home::react::spine_path) else {
                self.rig = None;
                return None;
            };
            cue_error = Some(cue);
            (
                path,
                once.map(Once::Cue),
                match reaction.when {
                    Trigger::Hold => Role::Special,
                    Trigger::Tap | Trigger::Double => Role::Touch,
                    _ => Role::Idle,
                },
            )
        } else if let Some(path) = screen.auto_rig.as_deref() {
            (path, None, Role::Idle)
        } else {
            self.rig = None;
            return None;
        };
        self.answer = None;
        self.idle = None;
        if self.rig.as_ref().is_some_and(|p| p.path != path) {
            self.rig = None;
        }
        let path_owned = if self.rig.is_none() {
            Some(path.to_owned())
        } else {
            None
        };
        let pack = self.rig.get_or_insert_with(|| Pack {
            path: path_owned.unwrap_or_default(),
            ..Pack::default()
        });
        // A transient cue alone leaves the still ready to return. Once this
        // pack supplies the idle loop, tapping it must not decode a portrait.
        pack.replaces_portrait |= once.is_none();
        if cue_error.is_none() {
            if screen.rig_still {
                pack.auto_once = None;
            } else if let Some((id, auto_role)) = pack.auto_once {
                once = Some(Once::Auto(id));
                role = auto_role;
            }
        }
        let request = Request {
            once,
            role,
            height: ((bounds.size.height.as_f32() * screen.scale).round() as u32).max(crate::spine::LOBBY_HEIGHT),
            still: screen.rig_still,
            flip: home.doc.hero.as_ref().is_some_and(|h| h.flip),
        };
        let (frame, finished) = match pack.sample(request, screen) {
            Ok(result) => result,
            Err(reason) => {
                *pack = Pack {
                    path: std::mem::take(&mut pack.path),
                    failed: true,
                    ..Pack::default()
                };
                if let Some(cue) = cue_error {
                    self.problem = Some((cue.index, reason));
                    self.stage.finish(cue);
                }
                return Some(None);
            }
        };
        match finished {
            Some(Once::Cue(done)) => self.stage.finish(done),
            Some(Once::Auto(id)) if pack.auto_once.is_some_and(|(cur, _)| cur == id) => {
                pack.auto_once = None;
            }
            _ => {}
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

#[test]
fn mirror_preserves_bgra_and_moves_the_original_frame_into_display() {
    let mut pixels = image::RgbaImage::new(2, 1);
    pixels.put_pixel(0, 0, image::Rgba([1, 2, 3, 4]));
    pixels.put_pixel(1, 0, image::Rgba([5, 6, 7, 8]));
    let original = pixels.as_raw().as_ptr();
    let image = display_image(pixels, true);
    let bytes = image.as_bytes(0).expect("pixels");
    assert_eq!(bytes, &[5, 6, 7, 8, 1, 2, 3, 4]);
    assert_eq!(original, bytes.as_ptr());
}

#[test]
fn repeated_taps_do_not_restart_or_cancel_a_hold() {
    let mut pack = Pack::default();
    assert!(pack.trigger(Role::Touch));
    let tap = pack.auto_once;
    assert!(pack.trigger(Role::Touch));
    assert_eq!(pack.auto_once, tap);
    assert!(pack.trigger(Role::Special));
    let special = pack.auto_once;
    assert_ne!(special, tap);
    assert!(pack.trigger(Role::Touch));
    assert!(pack.trigger(Role::Special));
    assert_eq!(pack.auto_once, special);
    pack.auto_once = None;
    assert!(pack.trigger(Role::Touch));
    assert_ne!(pack.auto_once, tap);
}
