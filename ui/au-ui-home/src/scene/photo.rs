//! Decode off the UI thread. An ArtState::Ready file can still be missing or
//! undecodable. The caller only starts a transition after a successful decode.

use std::io::Cursor;
use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use au_contracts::home::{ArtRef, ArtState, Idle};
use au_contracts::ids::CoverId;
use au_ui_kit::UiCx;
use gpui_kit::{App, Asset, RenderImage};
use image::codecs::{gif::GifDecoder, png::PngDecoder, webp::WebPDecoder};
use image::{
    AnimationDecoder as _, DynamicImage, Frame, ImageDecoder as _, ImageFormat, ImageReader, RgbaImage, imageops,
};
use tokio::sync::oneshot;

use super::masks::{Mask, separate};

#[derive(Clone, Hash, PartialEq)]
enum Source {
    Path(String),
    Cover(CoverId),
}

#[derive(Clone, Hash, PartialEq)]
pub(super) struct Request {
    source: Source,
    hero: bool,
    animated: bool,
    flip: bool,
    masks: bool,
    blur: u8,
}

impl Request {
    pub fn new(art: &ArtRef, state: &ArtState, ui: &UiCx, hero: Option<(bool, Idle)>, blur: f32) -> Option<Self> {
        let (source, animated) = if *art == ArtRef::Cover {
            let id = ui.engine.slices().playback.borrow().track.as_ref()?.cover?;
            (Source::Cover(id), false)
        } else if let ArtState::Ready { path, moving, .. } = state {
            (Source::Path(path.clone()), *moving)
        } else {
            return None;
        };
        let blur = if *art == ArtRef::Cover && hero.is_none() {
            blur.max(12.)
        } else {
            blur
        };
        Some(Self {
            source,
            hero: hero.is_some(),
            animated,
            flip: hero.is_some_and(|(flip, _)| flip),
            masks: hero.is_some_and(|(_, idle)| idle != Idle::Still),
            blur: blur.ceil().clamp(0., 64.) as u8,
        })
    }
}

pub(super) struct Photo {
    pub image: Arc<RenderImage>,
    pub dimensions: (f32, f32),
    pub opaque: bool,
    pub frost: Option<Arc<RenderImage>>,
    pub masks: Vec<Mask>,
}

impl Asset for Photo {
    type Source = Request;
    type Output = Option<Arc<Self>>;

    fn load(request: Request, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        // The engine is local on the web. Hand only its answer across to the decoder.
        let (send, receive) = oneshot::channel();
        let engine = UiCx::shared(cx).map(|ui| ui.engine.clone());
        let source = request.source.clone();
        cx.spawn(async move |_| {
            let result = match source {
                Source::Path(path) => CoverData::Path(path),
                Source::Cover(id) => {
                    let Some(engine) = &engine else { return };
                    let Ok(QueryResult::Cover(data)) = engine.query(Query::Cover { id, px: 512 }).await else {
                        return;
                    };
                    data
                }
            };
            #[cfg(target_family = "wasm")]
            let result = if let CoverData::Path(path) = result {
                let Some(engine) = engine else { return };
                let Ok(QueryResult::Bytes(bytes)) = engine.query(Query::Blob { path }).await else {
                    return;
                };
                CoverData::Bytes(bytes)
            } else {
                result
            };
            let _ = send.send(result);
        })
        .detach();
        async move {
            let bytes = match receive.await.ok()? {
                CoverData::Bytes(bytes) => bytes,
                #[cfg(not(target_family = "wasm"))]
                CoverData::Path(path) => {
                    let meta = std::fs::metadata(&path).ok()?;
                    if !meta.is_file() || meta.len() > 32 << 20 {
                        return None;
                    }
                    std::fs::read(path).ok()?
                }
                _ => return None,
            };
            decode(&bytes, &request).map(Arc::new)
        }
    }
}

fn frames(bytes: &[u8], moving: bool) -> Option<Vec<Frame>> {
    if bytes.len() > 32 << 20 {
        return None;
    }
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format()?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
    ) {
        return None;
    }
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 || w.max(h) > 8192 {
        return None;
    }
    let mut result = Vec::new();
    if moving && w.max(h) <= 2048 {
        let source = Cursor::new(bytes);
        let frames = match format {
            ImageFormat::Png => Some(PngDecoder::new(source).ok()?.apng().ok()?.into_frames()),
            ImageFormat::WebP => Some(WebPDecoder::new(source).ok()?.into_frames()),
            ImageFormat::Gif => Some(GifDecoder::new(source).ok()?.into_frames()),
            _ => None,
        };
        if let Some(frames) = frames {
            // Reserve half the lobby frame budget for each moving picture.
            let limit = ((32 << 20) / (w * h * 4)).min(600) as usize;
            for frame in frames.take(limit + 1) {
                if result.len() == limit {
                    result.truncate(1);
                    break;
                }
                result.push(frame.ok()?);
            }
        }
    }
    if result.is_empty() {
        let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
            .into_decoder()
            .ok()?;
        let orientation = decoder.orientation().ok()?;
        let mut image = DynamicImage::from_decoder(decoder).ok()?;
        image.apply_orientation(orientation);
        result.push(Frame::new(image.into_rgba8()));
    }
    Some(result)
}

fn decode(bytes: &[u8], request: &Request) -> Option<Photo> {
    let mut frames = frames(bytes, request.animated)?;
    let mut masks = Vec::new();
    let still = frames.len() == 1;
    let (w, h) = frames.first()?.buffer().dimensions();
    let opaque = still && frames[0].buffer().pixels().all(|p| p[3] == 255);
    for frame in &mut frames {
        let pixels = frame.buffer_mut();
        if request.flip {
            imageops::flip_horizontal_in_place(pixels);
        }
        if request.masks && still {
            masks = separate(pixels).unwrap_or_default();
        }
        for p in pixels.pixels_mut() {
            p.0.swap(0, 2);
        }
        if request.blur > 0 {
            *pixels = blurred(pixels, f32::from(request.blur), 1024);
        }
    }
    let frost = (!request.hero).then(|| {
        let soft = blurred(frames[0].buffer(), 16., 384);
        Arc::new(RenderImage::new([Frame::new(soft)]))
    });
    Some(Photo {
        image: Arc::new(RenderImage::new(frames)),
        dimensions: (w as f32, h as f32),
        opaque,
        frost,
        masks,
    })
}

fn blurred(input: &RgbaImage, sigma: f32, limit: u32) -> RgbaImage {
    let (w, h) = input.dimensions();
    let ratio = (limit as f32 / w.max(h) as f32).min(1.);
    let mut pixels = input.clone();
    for p in pixels.pixels_mut() {
        let alpha = u32::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    if ratio < 1. {
        let side = |n| ((n as f32 * ratio).round() as u32).max(1);
        pixels = imageops::thumbnail(&pixels, side(w), side(h));
    }
    let mut soft = imageops::fast_blur(&pixels, (sigma * ratio).max(1.));
    for p in soft.pixels_mut() {
        let alpha = u32::from(p[3]).max(1);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    soft
}
