//! Pictures from the engine: covers, scenes, art of skins.

use std::sync::Arc;

#[cfg(target_family = "wasm")]
use gpui_kit::img;
use gpui_kit::{App, Img, RenderImage, SharedString, Window};
use image::{RgbaImage, imageops};

/// The picture at a `path` of a slice. On a computer and a phone that is a file. In the browser it is only a key, and the
/// bytes come from the engine. Not for covers: they have an element of their own.
#[cfg(not(target_family = "wasm"))]
pub fn picture(path: impl Into<SharedString>) -> Img {
    local::at_most(path.into(), 1280)
}

/// The same for a card or a list, where it is small.
#[cfg(not(target_family = "wasm"))]
pub fn small_picture(path: impl Into<SharedString>) -> Img {
    local::at_most(path.into(), 640)
}

#[cfg(target_family = "wasm")]
pub fn small_picture(path: impl Into<SharedString>) -> Img {
    picture(path)
}

/// A picture that comes with the program, like the paper of a skin. Nothing until it is decoded. The `name` tells it from
/// all others.
#[cfg(not(target_family = "wasm"))]
pub fn packed_picture(
    name: impl Into<SharedString>,
    bytes: &'static [u8],
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    local::packed(name.into(), bytes, window, cx)
}

#[cfg(target_family = "wasm")]
pub fn packed_picture(
    _: impl Into<SharedString>,
    bytes: &'static [u8],
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let format = crate::cover::format_of(bytes)?;
    Arc::new(gpui_kit::Image::from_bytes(format, bytes.to_vec())).use_render_image(window, cx)
}

/// Makes the longer side `limit` pixels at most. What is transparent gives nothing of its colour to the edges.
pub fn shrink(image: RgbaImage, limit: u32) -> RgbaImage {
    let (w, h) = image.dimensions();
    let longest = w.max(h);
    if longest <= limit || limit == 0 {
        return image;
    }
    let side = |n: u32| ((u64::from(n) * u64::from(limit) / u64::from(longest)) as u32).max(1);
    let opaque = image.pixels().all(|pixel| pixel[3] == 255);
    let mut image = image;
    if opaque {
        return imageops::thumbnail(&image, side(w), side(h));
    }
    for pixel in image.pixels_mut() {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    let mut small = imageops::thumbnail(&image, side(w), side(h));
    for pixel in small.pixels_mut() {
        let alpha = u32::from(pixel[3]).max(1);
        for channel in &mut pixel.0[..3] {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    small
}

/// GPUI keeps every file it has ever shown, decoded and as large as it is. Here they are only as large as somebody sees
/// them, and those that were not drawn for longest go when there are too many. They are on the disk, and back in a moment.
#[cfg(not(target_family = "wasm"))]
mod local {
    use std::collections::HashMap;
    use std::future::Future;
    use std::hash::{Hash, Hasher};
    use std::sync::Arc;
    use std::time::Duration;

    use gpui_kit::{App, Asset, Global, Image, ImageCacheError, Img, RenderImage, SharedString, Window, img};
    use image::{Frame, RgbaImage};

    use super::shrink;

    /// What is on screen may be more.
    const LIMIT: usize = 16 << 20;
    /// Until it looks again when all of it was on screen.
    const AGAIN: Duration = Duration::from_secs(4);
    /// Of a file. What is larger is no picture for a tile.
    const LONGEST: u64 = 32 << 20;

    #[derive(Clone)]
    struct Key {
        name: SharedString,
        limit: u32,
        /// Otherwise the name is the path of a file.
        packed: Option<&'static [u8]>,
    }

    impl PartialEq for Key {
        fn eq(&self, other: &Self) -> bool {
            (&self.name, self.limit, self.packed.is_some()) == (&other.name, other.limit, other.packed.is_some())
        }
    }

    impl Eq for Key {}

    impl Hash for Key {
        fn hash<H: Hasher>(&self, state: &mut H) {
            (&self.name, self.limit, self.packed.is_some()).hash(state);
        }
    }

    impl Key {
        fn read(&self) -> Result<Vec<u8>, ImageCacheError> {
            if let Some(bytes) = self.packed {
                return Ok(bytes.to_vec());
            }
            if std::fs::metadata(self.name.as_ref())?.len() > LONGEST {
                return Err(ImageCacheError::Asset(format!("{} is too large", self.name).into()));
            }
            Ok(std::fs::read(self.name.as_ref())?)
        }
    }

    enum File {}

    impl Asset for File {
        type Source = Key;
        type Output = Result<Arc<RenderImage>, ImageCacheError>;

        fn load(key: Key, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
            let renderer = cx.svg_renderer();
            async move {
                let other = |text: String| ImageCacheError::Asset(text.into());
                let bytes = key.read()?;
                let format = crate::cover::format_of(&bytes)
                    .ok_or_else(|| other(format!("{} has an unknown format", key.name)))?;
                let whole = Image::from_bytes(format, bytes)
                    .to_image_data(renderer)
                    .map_err(|error| other(error.to_string()))?;
                Ok(smaller(&whole, key.limit).unwrap_or(whole))
            }
        }
    }

    /// `None` when it is small enough, or moves.
    fn smaller(image: &RenderImage, limit: u32) -> Option<Arc<RenderImage>> {
        let size = image.size(0);
        let (w, h) = (u32::try_from(size.width.0).ok()?, u32::try_from(size.height.0).ok()?);
        if image.frame_count() != 1 || w.max(h) <= limit {
            return None;
        }
        let pixels = RgbaImage::from_raw(w, h, image.as_bytes(0)?.to_vec())?;
        Some(Arc::new(RenderImage::new([Frame::new(shrink(pixels, limit))])))
    }

    struct Shown {
        image: Arc<RenderImage>,
        bytes: usize,
        /// The round in which it was drawn last.
        seen: u64,
    }

    #[derive(Default)]
    struct Kept {
        shown: HashMap<Key, Shown>,
        used: usize,
        round: u64,
        cleaning: bool,
    }

    impl Global for Kept {}

    impl Kept {
        /// Takes out what was not drawn in this round, the oldest first, until the rest fits.
        fn surplus(&mut self) -> Vec<(Key, Arc<RenderImage>)> {
            let mut old: Vec<_> = self
                .shown
                .iter()
                .filter(|(_, shown)| shown.seen < self.round)
                .map(|(key, shown)| (shown.seen, key.clone()))
                .collect();
            old.sort_by_key(|(seen, _)| *seen);
            let mut gone = Vec::new();
            for (_, key) in old {
                if self.used <= LIMIT {
                    break;
                }
                if let Some(shown) = self.shown.remove(&key) {
                    self.used = self.used.saturating_sub(shown.bytes);
                    gone.push((key, shown.image));
                }
            }
            gone
        }
    }

    pub(super) fn at_most(name: SharedString, limit: u32) -> Img {
        let key = Key {
            name,
            limit,
            packed: None,
        };
        img(move |window: &mut Window, cx: &mut App| shown(&key, window, cx))
    }

    pub(super) fn packed(
        name: SharedString,
        bytes: &'static [u8],
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<RenderImage>> {
        let key = Key {
            name,
            // One that is repeated has to keep its size.
            limit: u32::MAX,
            packed: Some(bytes),
        };
        shown(&key, window, cx)?.ok()
    }

    fn shown(key: &Key, window: &mut Window, cx: &mut App) -> Option<<File as Asset>::Output> {
        let result = window.use_asset::<File>(key, cx)?;
        if let Ok(image) = &result {
            keep(key, image, cx);
        }
        Some(result)
    }

    fn keep(key: &Key, image: &Arc<RenderImage>, cx: &mut App) {
        let kept = cx.default_global::<Kept>();
        let seen = kept.round;
        if let Some(shown) = kept.shown.get_mut(key) {
            shown.seen = seen;
            return;
        }
        let size = image.size(0);
        let bytes = size.width.0.max(0) as usize * size.height.0.max(0) as usize * 4 * image.frame_count().max(1);
        let image = image.clone();
        kept.used += bytes;
        kept.shown.insert(key.clone(), Shown { image, bytes, seen });
        if kept.used <= LIMIT || std::mem::replace(&mut kept.cleaning, true) {
            return;
        }
        clean(cx);
    }

    /// A view that has not changed is not drawn again, so nobody knows what is on screen. Everything is drawn once more,
    /// and what was not among it can go. A page that shows more than the limit is left alone until it is closed.
    fn clean(cx: &mut App) {
        cx.spawn(async move |cx| {
            loop {
                cx.update(|cx| {
                    cx.default_global::<Kept>().round += 1;
                    cx.refresh_windows();
                });
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let done = cx.update(|cx| {
                    let kept = cx.default_global::<Kept>();
                    let gone = kept.surplus();
                    kept.cleaning = kept.used > LIMIT;
                    let done = !kept.cleaning;
                    for (key, image) in gone {
                        cx.remove_asset::<File>(&key);
                        cx.drop_image(image, None);
                    }
                    done
                });
                if done {
                    break;
                }
                cx.background_executor().timer(AGAIN).await;
            }
        })
        .detach();
    }

    #[cfg(test)]
    mod tests {
        use gpui_kit::{Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, div, px};
        use image::ImageFormat;

        use super::*;

        /// 1 MB each when decoded.
        const SIDE: u32 = 512;

        struct Page {
            shown: std::ops::Range<usize>,
            bytes: &'static [u8],
        }

        impl Render for Page {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let pictures: Vec<_> = self
                    .shown
                    .clone()
                    .filter_map(|n| packed(format!("test/{n}").into(), self.bytes, window, cx))
                    .collect();
                div()
                    .size_full()
                    .children(pictures.into_iter().map(|picture| img(picture).size(px(20.))))
            }
        }

        fn used(cx: &mut gpui_kit::VisualTestContext) -> (usize, usize) {
            cx.update(|_, cx| {
                let kept = cx.default_global::<Kept>();
                (kept.used >> 20, kept.shown.len())
            })
        }

        fn rest(cx: &mut gpui_kit::VisualTestContext) {
            for _ in 0..4 {
                cx.executor().advance_clock(AGAIN);
                cx.run_until_parked();
            }
        }

        #[gpui_kit::test]
        fn what_is_on_screen_stays_and_the_rest_goes(cx: &mut TestAppContext) {
            let mut png = std::io::Cursor::new(Vec::new());
            RgbaImage::new(SIDE, SIDE)
                .write_to(&mut png, ImageFormat::Png)
                .expect("a picture");
            let bytes: &'static [u8] = Box::leak(png.into_inner().into_boxed_slice());
            let (page, cx) = cx.add_window_view(|_, _| Page { shown: 0..30, bytes });
            cx.run_until_parked();
            rest(cx);
            assert_eq!(used(cx), (30, 30), "a full page is over the limit and still complete");

            let show = |shown: std::ops::Range<usize>, cx: &mut gpui_kit::VisualTestContext| {
                page.update(cx, |page, cx| {
                    page.shown = shown;
                    cx.notify();
                });
                cx.run_until_parked();
                rest(cx);
            };
            show(0..2, cx);
            assert_eq!(used(cx), (LIMIT >> 20, LIMIT >> 20), "the page is closed");
            for turn in 0..10 {
                show(turn * 30..turn * 30 + 20, cx);
                assert_eq!(used(cx).0, 20, "turn {turn}");
                show(0..2, cx);
                assert!(used(cx).0 <= LIMIT >> 20, "turn {turn}");
            }
        }
    }
}

#[cfg(target_family = "wasm")]
pub fn picture(path: impl Into<SharedString>) -> Img {
    let path = path.into();
    img(move |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| window.use_asset::<web::Blob>(&path, cx))
}

#[cfg(target_family = "wasm")]
mod web {
    use std::future::Future;
    use std::sync::Arc;

    use au_contracts::engine::{Query, QueryResult};
    use gpui_kit::{App, Asset, Image, ImageCacheError, ImageFormat, RenderImage, SharedString};
    use tokio::sync::oneshot;

    use crate::registry::UiCx;

    /// Asked for once, then kept by GPUI as long as something shows it.
    pub(super) enum Blob {}

    impl Asset for Blob {
        type Source = SharedString;
        type Output = Result<Arc<RenderImage>, ImageCacheError>;

        fn load(path: SharedString, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
            let renderer = cx.svg_renderer();
            let (tell, answer) = oneshot::channel();
            // GPUI wants a future that may leave this thread. An answer of the engine may not, but its result may.
            if let Some(ui) = UiCx::shared(cx) {
                let asked = ui.engine.query(Query::Blob { path: path.to_string() });
                cx.spawn(async move |_| tell.send(asked.await)).detach();
            }
            async move {
                let other = |text: String| ImageCacheError::Asset(text.into());
                let bytes = match answer.await {
                    Ok(Ok(QueryResult::Bytes(bytes))) => bytes,
                    Ok(Ok(_)) => return Err(other(format!("{path} is no picture"))),
                    Ok(Err(error)) => return Err(other(error.message)),
                    Err(_) => return Err(other("the engine is not there".into())),
                };
                let format = format_of(&bytes).ok_or_else(|| other(format!("{path} has an unknown format")))?;
                Image::from_bytes(format, bytes)
                    .to_image_data(renderer)
                    .map_err(|error| other(error.to_string()))
            }
        }
    }

    fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
            [0xFF, 0xD8, 0xFF, ..] => Some(ImageFormat::Jpeg),
            [b'G', b'I', b'F', b'8', ..] => Some(ImageFormat::Gif),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
            [b'<', ..] => Some(ImageFormat::Svg),
            _ => None,
        }
    }
}
