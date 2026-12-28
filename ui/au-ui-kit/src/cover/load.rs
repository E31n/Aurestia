//! Asks the engine for a cover and decodes it away from the frame.

use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use gpui_kit::{AsyncApp, Context, Image, ImageFormat, RenderImage, SvgRenderer, Task, Window};

use super::CoverState;
use super::cache::{self, CacheKey};
use crate::registry::UiCx;

pub(super) fn start(
    key: CacheKey,
    ui: UiCx,
    renderer: SvgRenderer,
    retry: bool,
    window: &mut Window,
    cx: &mut Context<CoverState>,
) -> Task<()> {
    cx.spawn_in(window, async move |state, cx| {
        if retry {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(250))
                .await;
        }
        let image = fetch(key, &ui, renderer, cx).await;
        let _ = state.update(cx, |state, cx| {
            state.failed = image.is_none();
            state.image = image;
            cx.notify();
        });
    })
}

pub(super) async fn fetch(key: CacheKey, ui: &UiCx, renderer: SvgRenderer, cx: &AsyncApp) -> Option<Arc<RenderImage>> {
    if let Some(image) = cx.update(|cx| cache::get(cx, &key)) {
        return Some(image);
    }
    let answer = ui.engine.query(Query::Cover { id: key.id, px: key.px }).await;
    let Ok(QueryResult::Cover(data)) = answer else {
        return None;
    };
    let image = read(data, ui, renderer, cx).await?;
    Some(cx.update(|cx| cache::insert(cx, key, image)))
}

pub(super) async fn read(
    data: CoverData,
    _ui: &UiCx,
    renderer: SvgRenderer,
    cx: &AsyncApp,
) -> Option<Arc<RenderImage>> {
    let decoded = match data {
        CoverData::Bytes(bytes) => {
            cx.background_executor()
                .spawn(async move { decode(bytes, renderer) })
                .await
        }
        CoverData::Path(path) => {
            #[cfg(not(target_family = "wasm"))]
            {
                cx.background_executor()
                    .spawn(async move {
                        let bytes = std::fs::read(path).map_err(|_| ())?;
                        decode(bytes, renderer)
                    })
                    .await
            }
            #[cfg(target_family = "wasm")]
            {
                let Ok(QueryResult::Bytes(bytes)) = _ui.engine.query(Query::Blob { path }).await else {
                    return None;
                };
                cx.background_executor()
                    .spawn(async move { decode(bytes, renderer) })
                    .await
            }
        }
        _ => return None,
    };
    if decoded.is_err() {
        tracing::debug!("a cover could not be decoded");
    }
    decoded.ok()
}

fn decode(bytes: Vec<u8>, renderer: SvgRenderer) -> Result<Arc<RenderImage>, ()> {
    let format = format_of(&bytes).ok_or(())?;
    Image::from_bytes(format, bytes).to_image_data(renderer).map_err(|_| ())
}

pub(crate) fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
        [0xFF, 0xD8, 0xFF, ..] => Some(ImageFormat::Jpeg),
        [b'G', b'I', b'F', b'8', ..] => Some(ImageFormat::Gif),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
        [b'B', b'M', ..] => Some(ImageFormat::Bmp),
        [b'I', b'I', 0x2A, 0x00, ..] | [b'M', b'M', 0x00, 0x2A, ..] => Some(ImageFormat::Tiff),
        _ if bytes
            .iter()
            .copied()
            .find(|byte| !byte.is_ascii_whitespace())
            .is_some_and(|byte| byte == b'<') =>
        {
            Some(ImageFormat::Svg)
        }
        _ => None,
    }
}
