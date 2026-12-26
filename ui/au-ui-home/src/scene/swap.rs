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
        self.finished = visible.then(|| Rc::new(Cell::new(false)));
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
