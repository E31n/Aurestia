//! GPUI can mirror a vector plane but has no flip or blur flag for a colour texture.
//! Finish only the displayed frame, off the paint thread. Never queue up filters.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, EntityId, RenderImage, Task};
use image::{Frame, RgbaImage, imageops};

use super::photo::blurred;

type Image = Arc<RenderImage>;

pub(super) struct Surface {
    pub image: Image,
    pub app: AsyncApp,
}

impl Drop for Surface {
    fn drop(&mut self) {
        let image = self.image.clone();
        self.app
            .spawn(async move |cx| cx.update(|cx| cx.drop_image(image, None)))
            .detach();
    }
}

#[derive(Default)]
pub(super) struct Finish {
    source: Option<usize>,
    last: Option<Surface>,
    pending: Option<Task<()>>,
    next: Rc<RefCell<Option<Image>>>,
}

impl Finish {
    pub fn apply(&mut self, image: Option<Image>, flip: bool, blur: f32, view: EntityId, cx: &App) -> Option<Image> {
        if image.is_none() || (!flip && blur <= 0.) {
            if self.source.is_some() {
                *self = Self::default();
            }
            return image;
        }
        self.filter(image?, flip, blur, 1024, view, cx)
    }

    /// Frosted tiles share one small blurred poster for the duration of a moving scene.
    pub fn poster(&mut self, image: &Image, view: EntityId, cx: &App) -> Option<Image> {
        if let Some(last) = &self.last {
            return Some(last.image.clone());
        }
        self.filter(image.clone(), false, 16., 384, view, cx)
    }

    fn filter(&mut self, image: Image, flip: bool, blur: f32, limit: u32, view: EntityId, cx: &App) -> Option<Image> {
        if let Some(done) = self.next.take() {
            self.last = Some(Surface {
                image: done,
                app: cx.to_async(),
            });
            self.pending = None;
            return self.last.as_ref().map(|s| s.image.clone());
        }
        if self.pending.is_none() && self.source != Some(image.id.0) {
            self.source = Some(image.id.0);
            let next = self.next.clone();
            self.pending = Some(cx.spawn(async move |cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        let size = image.size(0);
                        let mut pixels = RgbaImage::from_raw(
                            size.width.0 as u32,
                            size.height.0 as u32,
                            image.as_bytes(0)?.to_vec(),
                        )?;
                        if flip {
                            imageops::flip_horizontal_in_place(&mut pixels);
                        }
                        if blur > 0. {
                            pixels = blurred(&pixels, blur.min(64.), limit);
                        }
                        Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
                    })
                    .await;
                *next.borrow_mut() = result;
                cx.update(|cx| cx.notify(view));
            }));
        }
        self.last.as_ref().map(|s| s.image.clone())
    }
}
