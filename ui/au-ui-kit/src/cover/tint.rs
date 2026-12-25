//! The two colours a widget can borrow from an album.

use std::collections::{HashMap, HashSet, VecDeque};

use au_contracts::ids::CoverId;
use au_theme::palette::palette;
use gpui_kit::{App, EntityId, Global, Hsla, RenderImage, Window, rgb};

use super::{CacheKey, UiCx, load};

#[derive(Clone, Copy, Debug)]
pub struct Tint {
    pub main: Hsla,
    pub ink: Hsla,
}

#[derive(Default)]
struct Tints {
    ready: HashMap<CoverId, Tint>,
    order: VecDeque<CoverId>,
    waiting: HashMap<CoverId, HashSet<EntityId>>,
}

impl Global for Tints {}

/// Register each view once, even when its fill and text need the same cover.
pub fn tint(id: CoverId, window: &mut Window, cx: &mut App) -> Option<Tint> {
    let cache = cx.default_global::<Tints>();
    if let Some(pair) = cache.ready.get(&id) {
        return Some(*pair);
    }
    let ui = UiCx::shared(cx).cloned()?;
    let views = cx.default_global::<Tints>().waiting.entry(id).or_default();
    let first = views.is_empty();
    views.insert(window.current_view());
    if first {
        let renderer = cx.svg_renderer();
        cx.spawn(async move |cx| {
            let image = load::fetch(CacheKey { id, px: 64 }, &ui, renderer, cx).await;
            let pair = match image {
                Some(image) => cx.background_executor().spawn(async move { extract(&image) }).await,
                None => None,
            };
            cx.update(|cx| {
                let cache = cx.default_global::<Tints>();
                let views = cache.waiting.remove(&id).unwrap_or_default();
                if let Some(pair) = pair {
                    if cache.ready.len() == 512
                        && let Some(old) = cache.order.pop_front()
                    {
                        cache.ready.remove(&old);
                    }
                    cache.order.push_back(id);
                    cache.ready.insert(id, pair);
                    for view in views {
                        cx.notify(view);
                    }
                }
            });
        })
        .detach();
    }
    None
}

fn extract(image: &RenderImage) -> Option<Tint> {
    let size = image.size(0);
    let mut rgba = image.as_bytes(0)?.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let seed = palette(&rgba, size.width.0 as u32, size.height.0 as u32).seed;
    let mut main = Hsla::from(rgb(u32::from_be_bytes([0, seed.r, seed.g, seed.b])));
    main.l = main.l.clamp(0.28, 0.62);
    // These endpoints are far enough apart for their 4.5:1 ranges to overlap.
    let dark = Hsla::from(rgb(0x020202));
    let light = Hsla::from(rgb(0xfefefe));
    let y = luminance(main) + 0.05;
    let ink = if y / (luminance(dark) + 0.05) >= (luminance(light) + 0.05) / y {
        dark
    } else {
        light
    };
    Some(Tint { main, ink })
}

fn luminance(colour: Hsla) -> f32 {
    let c = colour.to_rgb();
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}
