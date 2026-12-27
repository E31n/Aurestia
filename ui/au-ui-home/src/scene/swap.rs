//! Keep the old image while a replacement decodes. TimedTransformation
//! repeats forever, so use GPUI's finite opacity animation for this handoff.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Animation, AnimationExt as _, AnyElement, App, Div, IntoElement, Styled as _, Window};

use super::photo::{Photo, Request};

pub const FADE_MS: u64 = 240;

pub fn fade(elapsed_ms: u64, reduced: bool) -> f32 {
    if reduced {
        return 1.;
    }
    let t = (elapsed_ms as f32 / FADE_MS as f32).min(1.);
    t * t * (3. - 2. * t)
}

#[derive(Default)]
pub(super) struct Slot {
    request: Option<Request>,
    pub photo: Option<Arc<Photo>>,
    pub previous: Option<Arc<Photo>>,
    finished: Option<Rc<Cell<bool>>>,
    generation: usize,
}

/// Nobody draws it any more. The graphics card keeps its copy until it is told.
fn retire(photo: Option<Arc<Photo>>, mut window: Option<&mut Window>, cx: &mut App) {
    let Some(photo) = photo else { return };
    for image in std::iter::once(photo.image.clone()).chain(photo.frost.clone()) {
        cx.drop_image(image, window.as_deref_mut());
    }
}

impl Slot {
    pub fn update(&mut self, request: Option<Request>, visible: bool, window: &mut Window, cx: &mut App) {
        if !visible || self.finished.as_ref().is_some_and(|done| done.get()) {
            retire(self.previous.take(), Some(window), cx);
            self.finished = None;
        }
        if self.request != request {
            if let Some(old) = self.request.take() {
                cx.remove_asset::<Photo>(&old);
            }
            self.request = request;
        }
        let next = if let Some(key) = &self.request {
            let Some(result) = window.use_asset::<Photo>(key, cx) else {
                return;
            };
            result
        } else {
            None
        };
        if next.as_ref().map(|p| p.image.id) == self.photo.as_ref().map(|p| p.image.id) {
            return;
        }
        let old = std::mem::replace(&mut self.photo, next);
        retire(std::mem::replace(&mut self.previous, old), Some(window), cx);
        self.generation = self.generation.wrapping_add(1);
        // The packaged image is the initial ground. Animate replacements only
        // once there is a picture to transition from.
        let initial_ground = self.previous.is_none() && self.request.as_ref().is_some_and(Request::is_backdrop);
        self.finished = (visible && !initial_ground).then(|| Rc::new(Cell::new(false)));
        if !visible {
            retire(self.previous.take(), Some(window), cx);
        }
    }

    pub fn release(&mut self, cx: &mut App) {
        if let Some(key) = self.request.take() {
            cx.remove_asset::<Photo>(&key);
        }
        retire(self.photo.take(), None, cx);
        retire(self.previous.take(), None, cx);
        *self = Self::default();
    }

    /// A movie supplies its own frames. No static blend will run to retire the old photo.
    pub fn end_blend(&mut self, window: &mut Window, cx: &mut App) {
        retire(self.previous.take(), Some(window), cx);
        self.finished = None;
    }

    pub fn changing(&self) -> bool {
        self.finished.is_some()
    }

    pub fn blend(&self, layer: Div, name: &'static str, incoming: bool, reduced: bool) -> AnyElement {
        let Some(finished) = self.finished.clone() else {
            return layer.into_any_element();
        };
        if reduced {
            finished.set(true);
            return layer.opacity(if incoming { 1. } else { 0. }).into_any_element();
        }
        let ms = FADE_MS;
        let animation = Animation::new(Duration::from_millis(ms));
        layer
            .with_animation((name, self.generation), animation, move |layer, t| {
                let opacity = fade((t * ms as f32).round() as u64, reduced);
                finished.set(t >= 1.);
                layer.opacity(if incoming { opacity } else { 1. - opacity })
            })
            .into_any_element()
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::sync::Weak;

    use gpui_kit::{Context, ParentElement as _, Render, RenderImage, TestAppContext, VisualTestContext, div, img};

    use super::*;

    struct Stage {
        slot: Slot,
        wanted: Option<Request>,
    }

    impl Render for Stage {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.slot.update(self.wanted.clone(), true, window, cx);
            let shown = [&self.slot.previous, &self.slot.photo];
            div()
                .size_full()
                .children(shown.into_iter().flatten().map(|photo| img(photo.image.clone())))
        }
    }

    fn scene(name: &str) -> Request {
        Request::picture(format!("{}/tests/shots/{name}.png", env!("CARGO_MANIFEST_DIR")))
    }

    #[gpui_kit::test]
    fn ten_changes_of_the_scene_leave_one_picture(cx: &mut TestAppContext) {
        let (stage, cx) = cx.add_window_view(|_, _| Stage {
            slot: Slot::default(),
            wanted: None,
        });
        let mut seen: Vec<(Weak<Photo>, Weak<RenderImage>)> = Vec::new();
        for turn in 0..10 {
            let name = ["lobby-1280x960", "lobby-412x915"][turn % 2];
            stage.update(cx, |stage, cx| {
                stage.wanted = Some(scene(name));
                cx.notify();
            });
            cx.run_until_parked();
            // The old one has faded out.
            stage.update(cx, |stage, cx| {
                let photo = stage.slot.photo.as_ref().expect("the picture is there");
                seen.push((Arc::downgrade(photo), Arc::downgrade(&photo.image)));
                stage.slot.finished = Some(Rc::new(Cell::new(true)));
                cx.notify();
            });
            cx.run_until_parked();
        }
        let held = |seen: &[(Weak<Photo>, Weak<RenderImage>)]| {
            let photos = seen.iter().filter(|(photo, _)| photo.strong_count() > 0).count();
            let images = seen.iter().filter(|(_, image)| image.strong_count() > 0).count();
            (photos, images)
        };
        assert_eq!(held(&seen), (1, 1));
        let last = seen.last().and_then(|(_, image)| image.upgrade()).expect("it is shown");
        let there = |cx: &mut VisualTestContext| cx.update(|window, _| window.has_image_atlas_entry(&last));
        assert!(there(cx));

        stage.update(cx, |stage, cx| {
            stage.wanted = None;
            stage.slot.release(cx);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!there(cx), "the graphics card gives it back as well");
        drop(last);
        assert_eq!(held(&seen), (0, 0));
    }
}
