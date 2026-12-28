//! Raster rotation happens once at device resolution. The transparent margin
//! belongs to the painted image, never to the layout box.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::sync::Arc;

use au_contracts::engine::CoverData;
use gpui_kit::{App, Bounds, Global, IntoElement, Pixels, RenderImage, Styled, WeakEntity, Window, canvas, fill, px};
use image::{Frame, ImageBuffer, Rgba, RgbaImage, imageops::interpolate_bilinear};

use super::{CacheKey, Tokens, UiCx, cache, load};

#[derive(Clone, PartialEq, Eq, Hash)]
enum Source {
    Cover(CacheKey),
    Picture { path: String, contain: bool },
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Turn {
    source: Source,
    width: u32,
    height: u32,
    radius: u32,
    angle: u16,
}

impl cache::Key for Turn {
    const LIMIT: usize = 6 * 1024 * 1024;
}

struct Shown(Option<Arc<RenderImage>>);

#[derive(Default)]
struct Waiting(HashMap<Turn, HashSet<WeakEntity<Shown>>>);

impl Global for Waiting {}

pub(super) fn angle(degrees: f32) -> u16 {
    (degrees.rem_euclid(360.) * 2.).round() as u16 % 720
}

pub(super) fn cover(
    key: CacheKey,
    size: Pixels,
    radius: Pixels,
    angle: u16,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let scale = window.scale_factor();
    let side = (size.as_f32() * scale).ceil() as u32;
    Turn {
        source: Source::Cover(key),
        width: side,
        height: side,
        radius: (radius.as_f32() * scale).round() as u32,
        angle,
    }
    .request(window, cx)
}

/// Turn a still picture after layout, when its actual dimensions are known.
pub fn turned_picture(path: String, contain: bool, radius: Pixels, degrees: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let scale = window.scale_factor();
            Turn {
                source: Source::Picture { path, contain },
                width: (bounds.size.width.as_f32() * scale).ceil() as u32,
                height: (bounds.size.height.as_f32() * scale).ceil() as u32,
                radius: (radius.as_f32() * scale).round() as u32,
                angle: angle(degrees),
            }
            .request(window, cx)
        },
        move |bounds, image, window, cx| {
            let Some(image) = image else {
                window.paint_quad(fill(bounds, Tokens::get(cx).surface_raised).corner_radii(radius));
                return;
            };
            let size = image.size(0).map(|v| px(v.0 as f32 / window.scale_factor()));
            let area = Bounds::new(bounds.center() - size.center(), size);
            let _ = window.paint_image(area, area, Default::default(), image, 0, false);
        },
    )
    .size_full()
}

impl Turn {
    fn request(self, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        let id = hasher.finish();
        let shown = window.use_keyed_state::<Shown>(("turned", id), cx, |_, cx| {
            cx.on_release(|shown: &mut Shown, cx| cache::leave::<Turn>(shown.0.take(), cx))
                .detach();
            Shown(None)
        });
        if let Some(image) = cache::get(cx, &self) {
            shown.update(cx, |shown, _| shown.0 = Some(image.clone()));
            return Some(image);
        }
        if let Some(image) = shown.read(cx).0.clone() {
            return Some(image);
        }
        let ui = UiCx::shared(cx).cloned()?;
        let waiting = cx.default_global::<Waiting>().0.entry(self.clone()).or_default();
        let first = waiting.is_empty();
        waiting.insert(shown.downgrade());
        if !first {
            return None;
        }
        let renderer = cx.svg_renderer();
        cx.spawn(async move |cx| {
            let original = match &self.source {
                Source::Cover(key) => load::fetch(*key, &ui, renderer, cx).await,
                Source::Picture { path, .. } => load::read(CoverData::Path(path.clone()), &ui, renderer, cx).await,
            };
            let image = if let Some(original) = original {
                let turn = self.clone();
                cx.background_executor()
                    .spawn(async move { turn.rotate(&original) })
                    .await
            } else {
                None
            };
            cx.update(|cx| {
                let waiting = cx.default_global::<Waiting>().0.remove(&self).unwrap_or_default();
                if let Some(image) = image {
                    let image = cache::insert(cx, self, image);
                    for shown in waiting {
                        let _ = shown.update(cx, |shown, cx| {
                            shown.0 = Some(image.clone());
                            cx.notify();
                        });
                    }
                }
            });
        })
        .detach();
        None
    }

    fn rotate(&self, original: &RenderImage) -> Option<Arc<RenderImage>> {
        let size = original.size(0);
        let (w, h) = (size.width.0 as u32, size.height.0 as u32);
        if w == 0 || h == 0 {
            return None;
        }
        // Both images are BGRA. Interpolation treats the colour channels alike.
        let source = ImageBuffer::<Rgba<u8>, _>::from_raw(w, h, original.as_bytes(0)?)?;
        let (width, height) = (self.width as f32, self.height as f32);
        let (sx, sy) = (w as f32 / width, h as f32 / height);
        let contain = matches!(self.source, Source::Picture { contain: true, .. });
        let scale = if contain { sx.max(sy) } else { sx.min(sy) };
        let half_w = (w as f32 / scale).min(width) * 0.5;
        let half_h = (h as f32 / scale).min(height) * 0.5;
        let radius = (self.radius as f32).min(half_w).min(half_h);
        let (sin, cos) = (f32::from(self.angle) * 0.5).to_radians().sin_cos();
        let out_w = (width * cos.abs() + height * sin.abs()).ceil() as u32;
        let out_h = (height * cos.abs() + width * sin.abs()).ceil() as u32;
        // Do not allocate an unbounded canvas for an oversized widget.
        if u64::from(out_w) * u64::from(out_h) > 16 * 1024 * 1024 {
            return None;
        }
        let pixels = RgbaImage::from_fn(out_w, out_h, |x, y| {
            // Inverse map pixel centres to avoid holes between adjacent samples.
            let x = x as f32 + 0.5 - out_w as f32 * 0.5;
            let y = y as f32 + 0.5 - out_h as f32 * 0.5;
            let (u, v) = (cos * x + sin * y, cos * y - sin * x);
            let alpha = coverage(u.abs() - half_w, v.abs() - half_h, radius);
            if alpha == 0. {
                return Rgba([0; 4]);
            }
            let x = (u * scale + (w - 1) as f32 * 0.5).clamp(0., (w - 1) as f32);
            let y = (v * scale + (h - 1) as f32 * 0.5).clamp(0., (h - 1) as f32);
            let mut pixel = interpolate_bilinear(&source, x, y).unwrap_or(Rgba([0; 4]));
            pixel.0[3] = (f32::from(pixel.0[3]) * alpha).round() as u8;
            pixel
        });
        Some(Arc::new(RenderImage::new([Frame::new(pixels)])))
    }
}

/// Signed distance to a rounded rectangle, softened across one device pixel.
fn coverage(x: f32, y: f32, radius: f32) -> f32 {
    let distance = if x > -radius && y > -radius {
        (x + radius).hypot(y + radius) - radius
    } else {
        x.max(y)
    };
    (0.5 - distance).clamp(0., 1.)
}
