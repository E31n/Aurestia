//! Cache both backdrop strengths for the current cover. Decode once, outside the render loop.

use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use au_contracts::ids::CoverId;
use au_contracts::theme::Rgba;
use gpui_kit::{App, Global, Hsla, RenderImage, Task, Window};
use image::RgbaImage;

use super::process::process_pixels;
use crate::registry::UiCx;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    cover: CoverId,
    ink_muted: Rgba,
    veil: Rgba,
    is_dark: bool,
}

#[derive(Default)]
struct Store {
    image: Option<Arc<RenderImage>>,
    detailed: Option<Arc<RenderImage>>,
    for_key: Option<Key>,
    blurs: u64,
    _task: Option<Task<()>>,
    /// Old images replaced by a newer one. Released via `drop_image` on the next frame.
    retired: Vec<Arc<RenderImage>>,
}

impl Global for Store {}

/// The blurred cover currently ready to draw, if any.
pub fn current(cx: &App) -> Option<Arc<RenderImage>> {
    cx.try_global::<Store>().and_then(|store| store.image.clone())
}

pub(super) fn detailed(cx: &App) -> Option<Arc<RenderImage>> {
    cx.try_global::<Store>().and_then(|store| store.detailed.clone())
}

fn replace(store: &mut Store, images: (RenderImage, RenderImage)) {
    store.blurs += 1;
    if let Some(old) = store.image.replace(Arc::new(images.0)) {
        store.retired.push(old);
    }
    if let Some(old) = store.detailed.replace(Arc::new(images.1)) {
        store.retired.push(old);
    }
}

/// How many times a cover has been blurred in this app session.
pub fn blur_count(cx: &App) -> u64 {
    cx.try_global::<Store>().map_or(0, |store| store.blurs)
}

/// Replaces the shared backdrop directly with an already-decoded cover image, processed for the current theme.
///
/// Useful in tests that do not go through `Query::Cover`.
pub fn set_image(cover: CoverId, image: RgbaImage, cx: &mut App) {
    let goal = *theme::goal(cx);
    let key = key_of(cover, &goal);
    let images = render_pair(&image, key.ink_muted, key.veil, key.is_dark);
    let store = cx.default_global::<Store>();
    store.for_key = Some(key);
    store._task = None;
    replace(store, images);
    cx.refresh_windows();
}

/// Same as [`set_image`], taking raw RGBA bytes so crates without the `image` dependency can call it in tests.
pub fn set_image_rgba(cover: CoverId, width: u32, height: u32, rgba: Vec<u8>, cx: &mut App) {
    let Some(image) = RgbaImage::from_raw(width, height, rgba) else {
        tracing::warn!(width, height, "invalid RGBA buffer passed to backdrop::set_image_rgba");
        return;
    };
    set_image(cover, image, cx);
}

/// Keeps the shared backdrop aligned with `ThemeSlice.backdrop` and the goal theme colours.
///
/// Drains any replaced images via `cx.drop_image`. Safe to call on every frame: does nothing when nothing changed,
/// including during a 400 ms colour transition.
pub fn sync(window: &mut Window, cx: &mut App) {
    let retired = {
        let store = cx.default_global::<Store>();
        std::mem::take(&mut store.retired)
    };
    for old in retired {
        cx.drop_image(old, Some(&mut *window));
    }

    let wanted = theme::backdrop_cover(cx);
    let goal = *theme::goal(cx);
    let next_key = wanted.map(|cover| key_of(cover, &goal));

    let same = cx.default_global::<Store>().for_key == next_key;
    if same {
        return;
    }

    let store = cx.default_global::<Store>();
    store.for_key = next_key;
    store._task = None;

    let Some(key) = next_key else {
        if let Some(old) = store.detailed.take() {
            store.retired.push(old);
        }
        if let Some(old) = store.image.take() {
            store.retired.push(old);
        }
        return;
    };

    let Some(ui) = UiCx::shared(cx).cloned() else {
        return;
    };
    let engine = ui.engine;
    let task = cx.spawn(async move |cx| {
        let answer = engine.query(Query::Cover { id: key.cover, px: 512 }).await;
        let Ok(QueryResult::Cover(data)) = answer else {
            tracing::debug!("the backdrop cover could not be loaded");
            return;
        };
        let bytes = match data {
            CoverData::Bytes(bytes) => Some(bytes),
            CoverData::Path(path) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    cx.background_executor()
                        .spawn(async move { std::fs::read(path).ok() })
                        .await
                }
                #[cfg(target_family = "wasm")]
                {
                    match engine.query(Query::Blob { path }).await {
                        Ok(QueryResult::Bytes(bytes)) => Some(bytes),
                        _ => None,
                    }
                }
            }
            _ => None,
        };
        let Some(bytes) = bytes else {
            return;
        };
        let rendered = cx
            .background_executor()
            .spawn(async move { decode_and_blur(&bytes, key.ink_muted, key.veil, key.is_dark) })
            .await;
        let Some(render_image) = rendered else {
            tracing::debug!("the backdrop cover could not be decoded");
            return;
        };
        cx.update(|cx| {
            let store = cx.default_global::<Store>();
            if store.for_key != Some(key) {
                return;
            }
            replace(store, render_image);
            cx.refresh_windows();
        });
    });
    cx.default_global::<Store>()._task = Some(task);
}

/// Drops any retired images outside a render pass (used by tests checking release behaviour).
pub fn drain_retired(window: Option<&mut Window>, cx: &mut App) {
    let retired = {
        let store = cx.default_global::<Store>();
        std::mem::take(&mut store.retired)
    };
    let mut window = window;
    for old in retired {
        cx.drop_image(old, window.as_deref_mut());
    }
}

fn key_of(cover: CoverId, tokens: &theme::Tokens) -> Key {
    Key {
        cover,
        ink_muted: hsla_to_rgba(tokens.ink_muted),
        veil: hsla_to_rgba(tokens.veil),
        is_dark: tokens.background.l < 0.5,
    }
}

fn hsla_to_rgba(colour: Hsla) -> Rgba {
    let c = gpui_kit::Rgba::from(colour);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    Rgba((byte(c.r) << 24) | (byte(c.g) << 16) | (byte(c.b) << 8) | byte(c.a))
}

fn decode_and_blur(bytes: &[u8], ink_muted: Rgba, veil: Rgba, is_dark: bool) -> Option<(RenderImage, RenderImage)> {
    let decoded = image::load_from_memory(bytes).ok()?;
    Some(render_pair(&decoded.to_rgba8(), ink_muted, veil, is_dark))
}

fn render_pair(image: &RgbaImage, ink_muted: Rgba, veil: Rgba, is_dark: bool) -> (RenderImage, RenderImage) {
    let regular = process_pixels(image, ink_muted, veil, is_dark);
    let detailed = super::process::process_with_radius(image, ink_muted, veil, is_dark, 6);
    (to_render_image(regular), to_render_image(detailed))
}

fn to_render_image(mut rgba: RgbaImage) -> RenderImage {
    for pixel in rgba.pixels_mut() {
        // `RenderImage` expects BGRA pixels.
        pixel.0.swap(0, 2);
    }
    RenderImage::new([image::Frame::new(rgba)])
}
