//! GPUI can mirror a vector plane but has no flip or blur flag for a colour texture.
//! Finish only the displayed frame, off the paint thread. Never queue up filters.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, AsyncApp, RenderImage, Task};
use image::{Frame, RgbaImage, imageops};

use super::photo::blurred;

type Image = Arc<RenderImage>;

struct Surface {
    image: Image,
    app: AsyncApp,
}

impl Drop for Surface {
    fn drop(&mut self) {
        let image = self.image.clone();
        self.app.spawn(async move |cx| cx.update(|cx| cx.drop_image(image, None))).detach();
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
    pub fn apply(&mut self, image: Option<Image>, flip: bool, blur: f32, cx: &App) -> Option<Image> {
        if image.is_none() || (!flip && blur <= 0.) {
            if self.source.is_some() {
                *self = Self::default();
            }
            return image;
        }
        let image = image?;
        if let Some(done) = self.next.take() {
            self.last = Some(Surface { image: done, app: cx.to_async() });
            self.pending = None;
        }
        if self.pending.is_none() && self.source != Some(image.id.0) {
            self.source = Some(image.id.0);
            let next = self.next.clone();
            self.pending = Some(cx.spawn(async move |cx| {
                let result = cx.background_executor().spawn(async move {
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
                        pixels = blurred(&pixels, blur.min(64.), 1024);
                    }
                    Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
                }).await;
                *next.borrow_mut() = result;
                cx.refresh();
            }));
        }
        self.last.as_ref().map(|s| s.image.clone())
    }
}
