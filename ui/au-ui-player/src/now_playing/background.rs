//! The blurred cover behind the page: decoded and blurred once for each song, away from the frame.

use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use au_contracts::ids::CoverId;
use gpui_kit::{Context, RenderImage, Task};

use super::NowPlaying;

/// The blurred cover. It stays while the next one is on its way.
#[derive(Default)]
pub(super) struct Backdrop {
    pub(super) image: Option<Arc<RenderImage>>,
    /// What was asked for: `None` before the first look, `Some(None)` for a song without a cover.
    pub(super) for_cover: Option<Option<CoverId>>,
    pub(super) _task: Option<Task<()>>,
    /// Images a new one replaced. They are released after the next picture of the page.
    pub(super) retired: Vec<Arc<RenderImage>>,
}

impl NowPlaying {
    pub(super) fn sync_backdrop(&mut self, cx: &mut Context<Self>) {
        let cover = self
            .ui
            .engine
            .slices()
            .playback
            .borrow()
            .track
            .as_ref()
            .and_then(|track| track.cover);
        if self.backdrop.for_cover == Some(cover) {
            return;
        }
        self.backdrop.for_cover = Some(cover);
        self.backdrop._task = None;
        let Some(id) = cover else {
            if let Some(old) = self.backdrop.image.take() {
                self.backdrop.retired.push(old);
            }
            return;
        };
        let engine = self.ui.engine.clone();
        let task = cx.spawn(async move |view, cx| {
            let answer = engine.query(Query::Cover { id, px: 64 }).await;
            let Ok(QueryResult::Cover(data)) = answer else {
                tracing::debug!("the background cover could not be loaded");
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
            let blurred = cx
                .background_executor()
                .spawn(async move { decode_and_blur(&bytes) })
                .await;
            let Some(blurred) = blurred else {
                tracing::debug!("the background cover could not be decoded");
                return;
            };
            let _ = view.update(cx, |view, cx| {
                if view.backdrop.for_cover != Some(Some(id)) {
                    return;
                }
                if let Some(old) = view.backdrop.image.replace(Arc::new(blurred)) {
                    view.backdrop.retired.push(old);
                }
                cx.notify();
            });
        });
        self.backdrop._task = Some(task);
    }
}

fn decode_and_blur(bytes: &[u8]) -> Option<RenderImage> {
    let decoded = image::load_from_memory(bytes).ok()?;
    let small = decoded.thumbnail(64, 64).to_rgba8();
    let mut pixels = image::imageops::blur(&small, 2.5);
    for pixel in pixels.pixels_mut() {
        // `RenderImage` holds its frames as BGRA.
        pixel.0.swap(0, 2);
    }
    Some(RenderImage::new([image::Frame::new(pixels)]))
}
