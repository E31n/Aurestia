//! Asks the engine for a cover and decodes it away from the frame.

use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use gpui_kit::{Context, Image, ImageFormat, RenderImage, SvgRenderer, Task, Window};

use super::CoverState;
use super::cache::{CacheKey, insert};
use crate::registry::UiCx;

pub(super) fn start(
    key: CacheKey,
    ui: UiCx,
    renderer: SvgRenderer,
    window: &mut Window,
    cx: &mut Context<CoverState>,
) -> Task<()> {
    cx.spawn_in(window, async move |state, cx| {
        let answer = ui.engine.query(Query::Cover { id: key.id, px: key.px }).await;
        let data = match answer {
            Ok(QueryResult::Cover(data)) => data,
            _ => return,
        };
        let decoded = match data {
            CoverData::Bytes(bytes) => {
                let renderer = renderer.clone();
                cx.background_executor()
                    .spawn(async move { decode(bytes, renderer) })
                    .await
            }
            CoverData::Path(path) => {
                #[cfg(not(target_family = "wasm"))]
                {
                    let renderer = renderer.clone();
                    cx.background_executor()
                        .spawn(async move {
                            let bytes: Vec<u8> = std::fs::read(path).map_err(|_| ())?;
                            decode(bytes, renderer)
                        })
                        .await
                }
                #[cfg(target_family = "wasm")]
                {
                    let answer = ui.engine.query(Query::Blob { path }).await;
                    let bytes = match answer {
                        Ok(QueryResult::Bytes(bytes)) => bytes,
                        _ => return,
                    };
                    let renderer = renderer.clone();
                    cx.background_executor()
                        .spawn(async move { decode(bytes, renderer) })
                        .await
                }
            }
            _ => return,
        };
        let Ok(image) = decoded else {
            tracing::debug!("a cover could not be decoded");
            return;
        };
        let stored = cx.update(|window, cx| insert(cx, Some(window), key, image)).ok();
        let Some(image) = stored else {
            return;
        };
        let _ = state.update(cx, |state, cx| {
            state.image = Some(image);
            cx.notify();
        });
    })
}

fn decode(bytes: Vec<u8>, renderer: SvgRenderer) -> Result<Arc<RenderImage>, ()> {
    let format = format_of(&bytes).ok_or(())?;
    Image::from_bytes(format, bytes).to_image_data(renderer).map_err(|_| ())
}

fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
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
