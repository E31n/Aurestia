//! Decode off the UI thread. An ArtState::Ready file can still be missing or
//! undecodable. The caller only starts a transition after a successful decode.

use std::io::Cursor;
use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use au_contracts::home::{ArtRef, ArtState, Hero, Idle};
use au_contracts::ids::CoverId;
use au_ui_kit::{UiCx, shrink};
use gpui_kit::{App, Asset, Pixels, RenderImage, Window};
use image::{DynamicImage, Frame, ImageDecoder as _, ImageFormat, ImageReader, RgbaImage, imageops};
use tokio::sync::oneshot;

use super::masks::{Mask, separate};

#[derive(Clone, Hash, PartialEq)]
enum Source {
    Path(String),
    Cover(CoverId),
    Backdrop,
}

const BACKDROP: &[u8] = include_bytes!(env!("AURESTIA_BACKDROP"));

#[derive(Clone, Hash, PartialEq)]
pub(super) struct Request {
    source: Source,
    /// Height of the portrait slot in physical pixels, including motion headroom.
    portrait_height: Option<u32>,
    flip: bool,
    masks: bool,
    blur: u8,
    /// The longer side, in pixels. More than the window has is only a burden.
    limit: u32,
}

impl Request {
    pub fn is_backdrop(&self) -> bool {
        matches!(self.source, Source::Backdrop)
    }

    pub fn backdrop(blur: f32, window: &Window) -> Self {
        Self {
            source: Source::Backdrop,
            portrait_height: None,
            flip: false,
            masks: false,
            blur: blur.ceil().clamp(0., 64.) as u8,
            limit: longest(window),
        }
    }

    pub fn new(
        art: &ArtRef,
        state: &ArtState,
        ui: &UiCx,
        hero: Option<(&Hero, Pixels)>,
        blur: f32,
        window: &Window,
    ) -> Option<Self> {
        let source = if *art == ArtRef::Cover {
            match ui
                .engine
                .slices()
                .playback
                .borrow()
                .track
                .as_ref()
                .and_then(|t| t.cover)
            {
                Some(id) => Source::Cover(id),
                None if hero.is_none() => return Some(Self::backdrop(blur, window)),
                None => return None,
            }
        } else if let ArtState::Ready {
            path, moving: false, ..
        } = state
        {
            Source::Path(path.clone())
        } else if hero.is_none() && !matches!(state, ArtState::Ready { moving: true, .. }) {
            return Some(Self::backdrop(blur, window));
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
            portrait_height: hero.map(|(_, height)| portrait_bucket(f32::from(height) * window.scale_factor())),
            flip: hero.is_some_and(|(hero, _)| hero.flip),
            masks: hero.is_some_and(|(hero, _)| hero.idle != Idle::Still),
            blur: blur.ceil().clamp(0., 64.) as u8,
            limit: longest(window),
        })
    }
}

#[cfg(test)]
impl Request {
    pub fn picture(path: String) -> Self {
        Self {
            source: Source::Path(path),
            portrait_height: None,
            flip: false,
            masks: false,
            blur: 0,
            limit: 320,
        }
    }
}

// A portrait is fitted by height, even on an ultrawide display. Leave room
// for gestures and round up so small resizes reuse the same decoded asset.
fn portrait_bucket(height: f32) -> u32 {
    ((height * 1.1 / 128.).ceil().clamp(1., 30.) as u32) * 128
}

fn image_limit(request: &Request, width: u32, height: u32) -> u32 {
    match request.portrait_height {
        Some(slot) => request.limit.min((slot * width.max(height)).div_ceil(height)),
        None => request.limit,
    }
}

/// In steps, so that a window that is made larger does not ask for the picture again and again.
fn longest(window: &Window) -> u32 {
    let size = window.viewport_size();
    let wanted = size.width.max(size.height).as_f32() * window.scale_factor();
    [1280, 1920, 2560, 3200]
        .into_iter()
        .find(|step| *step as f32 >= wanted)
        .unwrap_or(3840)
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
                Source::Backdrop => return,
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
            let data = receive.await.ok().and_then(read);
            picture(data.as_deref(), &request).map(Arc::new)
        }
    }
}

fn read(data: CoverData) -> Option<Vec<u8>> {
    match data {
        CoverData::Bytes(bytes) => Some(bytes),
        #[cfg(not(target_family = "wasm"))]
        CoverData::Path(path) => {
            let meta = std::fs::metadata(&path).ok()?;
            if !meta.is_file() || meta.len() > 32 << 20 {
                return None;
            }
            std::fs::read(path).ok()
        }
        _ => None,
    }
}

fn picture(data: Option<&[u8]>, request: &Request) -> Option<Photo> {
    data.and_then(|bytes| decode(bytes, request)).or_else(|| {
        if request.portrait_height.is_some() {
            return None;
        }
        decode(BACKDROP, request)
    })
}

#[test]
fn missing_and_corrupt_backgrounds_use_the_embedded_scene_only() {
    let mut request = Request::picture(String::new());
    let scene = picture(None, &request).expect("packaged background");
    assert!(scene.opaque);
    let raster = scene.image.size(0);
    assert_eq!((raster.width.0, raster.height.0), (320, 180));
    assert_eq!(scene.dimensions.0 / scene.dimensions.1, 16. / 9.);
    assert_eq!(
        picture(Some(b"invalid"), &request).unwrap().dimensions,
        scene.dimensions
    );
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::new(24, 36).write_to(&mut bytes, ImageFormat::Png).unwrap();
    let custom = picture(Some(bytes.get_ref()), &request).expect("theme overrides the default");
    assert_eq!(custom.dimensions, (24., 36.));
    request.portrait_height = Some(320);
    assert!(picture(None, &request).is_none());
    assert!(picture(Some(b"invalid"), &request).is_none());
}

fn decode(bytes: &[u8], request: &Request) -> Option<Photo> {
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
    let mut decoder = ImageReader::with_format(Cursor::new(bytes), format)
        .into_decoder()
        .ok()?;
    let orientation = decoder.orientation().ok()?;
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let (w, h) = (image.width(), image.height());
    let mut pixels = shrink(image.into_rgba8(), image_limit(request, w, h));
    let opaque = pixels.pixels().all(|p| p[3] == 255);
    if request.flip {
        imageops::flip_horizontal_in_place(&mut pixels);
    }
    let masks = if request.masks {
        separate(&pixels).unwrap_or_default()
    } else {
        Vec::new()
    };
    for p in pixels.pixels_mut() {
        p.0.swap(0, 2);
    }
    if request.blur > 0 {
        pixels = blurred(pixels, f32::from(request.blur), 1024);
    }
    let frost = request.portrait_height.is_none().then(|| {
        let soft = if opaque {
            blur_scaled(&pixels, 16., 384)
        } else {
            blurred(pixels.clone(), 16., 384)
        };
        Arc::new(RenderImage::new([Frame::new(soft)]))
    });
    Some(Photo {
        image: Arc::new(RenderImage::new([Frame::new(pixels)])),
        // Keep layout and hit testing independent of thumbnail rounding.
        dimensions: (w as f32, h as f32),
        opaque,
        frost,
        masks,
    })
}

#[test]
fn portrait_size_tracks_the_slot_and_preserves_wide_art() {
    let mut request = Request::picture(String::new());
    request.limit = 1920;
    assert_eq!(image_limit(&request, 2048, 1905), 1920);
    let slot = portrait_bucket(960.);
    assert_eq!(slot, portrait_bucket(961.));
    assert!(slot >= 960);
    request.portrait_height = Some(slot);
    assert_eq!(image_limit(&request, 1400, 2048), slot);
    assert_eq!(image_limit(&request, 2048, 1024), 1920);
    let limit = image_limit(&request, 2048, 1905);
    assert!(limit < 1280 && limit * 1905 / 2048 >= slot);
}

fn blur_scaled(input: &RgbaImage, sigma: f32, limit: u32) -> RgbaImage {
    let (w, h) = input.dimensions();
    let ratio = (limit as f32 / w.max(h) as f32).min(1.);
    if ratio < 1. {
        let side = |n| ((n as f32 * ratio).round() as u32).max(1);
        let small = imageops::thumbnail(input, side(w), side(h));
        imageops::fast_blur(&small, (sigma * ratio).max(1.))
    } else {
        imageops::fast_blur(input, sigma.max(1.))
    }
}

/// The decoded frame is already ours. Reuse its storage for premultiplication
/// instead of cloning a full-size background or movie frame.
pub(super) fn blurred(mut pixels: RgbaImage, sigma: f32, limit: u32) -> RgbaImage {
    if pixels.pixels().all(|p| p[3] == 255) {
        return blur_scaled(&pixels, sigma, limit);
    }
    for p in pixels.pixels_mut() {
        let alpha = u32::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * alpha + 127) / 255) as u8;
        }
    }
    let mut soft = blur_scaled(&pixels, sigma, limit);
    for p in soft.pixels_mut() {
        let alpha = u32::from(p[3]).max(1);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    soft
}
