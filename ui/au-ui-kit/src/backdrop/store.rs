//! Cache both backdrop strengths for the current cover. Decode once, outside the render loop.

use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use au_contracts::ids::CoverId;
use au_contracts::theme::Rgba;
use gpui_kit::{App, Global, Hsla, RenderImage, Task, Window};
use image::{Pixel as _, RgbaImage};

use super::process::{BOX_RADIUS, process_with_radius};
use super::{ColorStyle, stage};
use crate::registry::UiCx;
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    cover: CoverId,
    ink_muted: Rgba,
    veil: Rgba,
    is_dark: bool,
    monochrome: bool,
    blur: u8,
}

#[derive(Default)]
struct Store {
    blur: Option<u8>,
    image: Option<Arc<RenderImage>>,
    detailed: Option<Arc<RenderImage>>,
    for_key: Option<Key>,
    failed_play: Option<(u64, bool)>,
    blurs: u64,
    _task: Option<Task<()>>,
    /// Old images replaced by a newer one. Released via `drop_image` on the next frame.
    retired: Vec<Arc<RenderImage>>,
}

impl Global for Store {}

/// Invalidate both backdrop strengths together. Keep displaying the previous
/// frame until the worker has finished the replacement.
pub fn set_blur(percent: u8, cx: &mut App) {
    let store = cx.default_global::<Store>();
    let percent = percent.min(100);
    if store.blur.unwrap_or(super::DEFAULT_BLUR) != percent {
        store.blur = Some(percent);
        cx.refresh_windows();
    }
}

/// The blurred cover currently ready to draw, if any.
pub fn current(cx: &App) -> Option<Arc<RenderImage>> {
    cx.try_global::<Store>().and_then(|store| store.image.clone())
}

pub(super) fn detailed(cx: &App) -> Option<Arc<RenderImage>> {
    cx.try_global::<Store>().and_then(|store| store.detailed.clone())
}

/// Artwork drives the spectrum, while the front rim uses the scheme's text colour.
/// Both the stage and chooser read the same already-sampled colours.
pub fn visualizer_colors(style: ColorStyle, cx: &App) -> [Hsla; 4] {
    let tokens = theme::Tokens::get(cx);
    let [a, b, c] = match theme::album(cx) {
        Some(album) if style != ColorStyle::Mono => {
            let colors = if tokens.gradient_enabled() {
                album.gradient
            } else {
                [album.single; 3]
            };
            colors.map(|rgb| theme::colour(rgb.into()))
        }
        _ => [tokens.viz1, tokens.viz2, tokens.viz3],
    };
    [a, b, c, tokens.ink]
}

struct Images {
    regular: RenderImage,
    detailed: Option<RenderImage>,
}

fn replace(store: &mut Store, images: Images) {
    store.failed_play = None;
    store.blurs += 1;
    if let Some(old) = store.image.replace(Arc::new(images.regular)) {
        store.retired.push(old);
    }
    if let Some(old) = std::mem::replace(&mut store.detailed, images.detailed.map(Arc::new)) {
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
    if let Some(album) = stage::from_cover(&image, theme::goal(cx).background.l < 0.5) {
        theme::set_album(cover, album, cx);
    }
    let key = key_of(cover, theme::goal(cx), cx);
    let images = render_pair(image, key);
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

fn same_attempt(previous: (u64, bool), play: u64, playing: bool) -> bool {
    // A failed prefetch must not spend the retry reserved for audible playback.
    previous.0 == play && (previous.1 || !playing)
}

/// Keeps the shared backdrop aligned with `ThemeSlice.backdrop` and the goal theme colours.
///
/// Drains any replaced images via `cx.drop_image`. Safe to call on every frame: does nothing when nothing changed,
/// including during a 400 ms colour transition.
pub fn sync(window: &mut Window, cx: &mut App) {
    if !window.is_visible() {
        return;
    }
    drain_retired(Some(&mut *window), cx);

    let wanted = theme::backdrop_cover(cx);
    let goal = *theme::goal(cx);
    let next_key = wanted.map(|cover| key_of(cover, &goal, cx));

    if let Some(store) = cx.try_global::<Store>()
        && store.for_key == next_key
        && store.failed_play.is_none_or(|last| {
            UiCx::shared(cx).is_none_or(|ui| {
                let slice = ui.engine.slices().playback.borrow();
                same_attempt(
                    last,
                    slice.play,
                    slice.status == au_contracts::engine::PlayStatus::Playing,
                )
            })
        })
    {
        return;
    }

    let store = cx.default_global::<Store>();
    store.for_key = next_key;
    store.failed_play = None;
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
    let play = {
        let slice = engine.slices().playback.borrow();
        (slice.play, slice.status == au_contracts::engine::PlayStatus::Playing)
    };
    let sample = theme::album(cx).is_none();
    let task = cx.spawn(async move |cx| {
        let mut key = key;
        let mut rendered = None;
        for attempt in 0..2 {
            if attempt == 1 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
            }
            let Ok(QueryResult::Cover(data)) = engine.query(Query::Cover { id: key.cover, px: 512 }).await else {
                continue;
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
            let Some(bytes) = bytes else { continue };
            let Some((image, album)) = cx
                .background_executor()
                .spawn(async move {
                    let image = image::load_from_memory(&bytes).ok()?.into_rgba8();
                    let album = if sample {
                        stage::from_cover(&image, key.is_dark)
                    } else {
                        None
                    };
                    Some((image, album))
                })
                .await
            else {
                continue;
            };
            // Choose the final ink and veil before blurring. Updating the in-flight
            // key here keeps a new theme from queuing a second decode of this cover.
            if let Some(album) = album {
                let Some(updated) = cx.update(|cx| {
                    if cx.global::<Store>().for_key != Some(key)
                        || theme::backdrop_cover(cx) != Some(key.cover)
                        || (theme::goal(cx).background.l < 0.5) != key.is_dark
                    {
                        return None;
                    }
                    theme::set_album(key.cover, album, cx);
                    let updated = key_of(key.cover, theme::goal(cx), cx);
                    cx.global_mut::<Store>().for_key = Some(updated);
                    Some(updated)
                }) else {
                    return;
                };
                key = updated;
            }
            rendered = Some(
                cx.background_executor()
                    .spawn(async move { render_pair(image, key) })
                    .await,
            );
            break;
        }
        cx.update(|cx| {
            let store = cx.default_global::<Store>();
            if store.for_key != Some(key) {
                return;
            }
            if let Some(images) = rendered {
                replace(store, images);
            } else {
                store.failed_play = Some(play);
                store.retired.extend(store.image.take());
                store.retired.extend(store.detailed.take());
            }
            cx.refresh_windows();
        });
    });
    cx.default_global::<Store>()._task = Some(task);
}

/// Cancel pending work and unload both versions. Clearing the key lets the
/// same track request its artwork again when the window returns.
pub fn release(window: &mut Window, cx: &mut App) {
    let store = cx.default_global::<Store>();
    store._task = None;
    store.for_key = None;
    store.failed_play = None;
    store.retired.extend(store.image.take());
    store.retired.extend(store.detailed.take());
    drain_retired(Some(window), cx);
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

fn key_of(cover: CoverId, tokens: &theme::Tokens, cx: &App) -> Key {
    Key {
        cover,
        ink_muted: hsla_to_rgba(tokens.ink_muted),
        veil: hsla_to_rgba(tokens.veil),
        is_dark: tokens.background.l < 0.5,
        monochrome: theme::Tokens::color_style(cx) == ColorStyle::Mono,
        blur: cx
            .try_global::<Store>()
            .and_then(|store| store.blur)
            .unwrap_or(super::DEFAULT_BLUR),
    }
}

fn hsla_to_rgba(colour: Hsla) -> Rgba {
    let c = gpui_kit::Rgba::from(colour);
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    Rgba((byte(c.r) << 24) | (byte(c.g) << 16) | (byte(c.b) << 8) | byte(c.a))
}

fn radii(percent: u8) -> (usize, usize) {
    let scale = |radius| (radius * usize::from(percent) + 50usize) / 100usize;
    (scale(BOX_RADIUS), scale(6))
}

fn render_pair(mut image: RgbaImage, key: Key) -> Images {
    // Frosted panels use the same image as the main page. Desaturate after
    // sampling the original cover and before clamping contrast for both.
    if key.monochrome {
        for pixel in image.pixels_mut() {
            let grey = pixel.to_luma()[0];
            pixel.0[..3].fill(grey);
        }
    }
    let (regular, detailed) = radii(key.blur);
    let standard = to_render_image(process_with_radius(
        &image,
        key.ink_muted,
        key.veil,
        key.is_dark,
        regular,
    ));
    // Keep the original image and its contrast veil when the blur slider is at zero.
    let detail = (key.blur > 0).then(|| to_render_image(stage::album_light(&image, key.is_dark, detailed.max(1))));
    Images {
        regular: standard,
        detailed: detail,
    }
}

fn to_render_image(mut rgba: RgbaImage) -> RenderImage {
    for pixel in rgba.pixels_mut() {
        // `RenderImage` expects BGRA pixels.
        pixel.0.swap(0, 2);
    }
    RenderImage::new([image::Frame::new(rgba)])
}

#[cfg(test)]
mod blur_tests {
    #[test]
    fn loading_does_not_spend_the_playback_retry() {
        assert!(super::same_attempt((7, false), 7, false));
        assert!(!super::same_attempt((7, false), 7, true));
        assert!(super::same_attempt((7, true), 7, false));
        assert!(super::same_attempt((7, true), 7, true));
        assert!(!super::same_attempt((7, true), 8, true));
    }

    #[test]
    fn two_thirds_by_default_and_original_at_maximum() {
        assert_eq!(super::radii(super::super::DEFAULT_BLUR), (12, 4));
        assert_eq!(super::radii(100), (18, 6));
        assert_eq!(super::radii(0), (0, 0));
    }
}
