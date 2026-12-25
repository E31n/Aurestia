//! Covers of results a source told us about, asked for with `Query::RemoteCover`.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult};
use au_contracts::ids::SourceId;
use au_ui_kit::{IconName, Tokens, UiCx};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    App, Context, ElementId, Image, ImageFormat, IntoElement, ObjectFit, ParentElement, Pixels, RenderImage,
    RenderOnce, Styled, StyledImage as _, SvgRenderer, Task, Window, div, img, px,
};

/// A cover that lives behind a source's key rather than in the library.
#[derive(IntoElement)]
pub(crate) struct RemoteCover {
    source: SourceId,
    key: String,
    size: Pixels,
}

impl RemoteCover {
    pub(crate) fn new(source: SourceId, key: String, size: Pixels) -> Self {
        Self { source, key, size }
    }
}

struct RemoteCoverState {
    image: Option<Arc<RenderImage>>,
    /// Kept so that dropping the element cancels the query and the decode.
    _task: Option<Task<()>>,
}

impl RenderOnce for RemoteCover {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        let size = self.size;
        let radius = corner_radius(size);
        let note = (size.as_f32() * 0.32).clamp(10.0, 32.0);
        let mut base = div()
            .size(size)
            .rounded(radius)
            .bg(tokens.surface_raised)
            .relative()
            .overflow_hidden()
            .child(
                div().size_full().flex().items_center().justify_center().child(
                    Icon::new(IconName::MusicNote)
                        .with_size(gpui_kit::component::Size::Size(px(note)))
                        .text_color(tokens.ink_subtle),
                ),
            );

        let px_size = target_px(size, window.scale_factor());
        let key = RemoteCoverKey {
            source: self.source,
            key: self.key,
            px: px_size,
        };
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let state_key: ElementId = ("remote-cover", hasher.finish()).into();
        let ui = UiCx::shared(cx).cloned();
        let renderer = cx.svg_renderer();
        let state = window.use_keyed_state::<RemoteCoverState>(state_key, cx, move |window, cx| {
            if let Some(ui) = ui {
                let task = load(key, ui, renderer, window, cx);
                RemoteCoverState {
                    image: None,
                    _task: Some(task),
                }
            } else {
                RemoteCoverState {
                    image: None,
                    _task: None,
                }
            }
        });
        if let Some(image) = state.read(cx).image.clone() {
            base = base.child(
                img(image)
                    .w(size)
                    .h(size)
                    .object_fit(ObjectFit::Cover)
                    .rounded(radius)
                    .absolute()
                    .top_0()
                    .left_0(),
            );
        }
        base
    }
}

#[derive(Clone, Hash)]
struct RemoteCoverKey {
    source: SourceId,
    key: String,
    px: u32,
}

fn load(
    key: RemoteCoverKey,
    ui: UiCx,
    renderer: SvgRenderer,
    window: &mut Window,
    cx: &mut Context<RemoteCoverState>,
) -> Task<()> {
    cx.spawn_in(window, async move |state, cx| {
        let answer = ui
            .engine
            .query(Query::RemoteCover {
                source: key.source,
                key: key.key.clone(),
                px: key.px,
            })
            .await;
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
            tracing::debug!("a remote cover could not be decoded");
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

fn corner_radius(size: Pixels) -> Pixels {
    if size <= px(64.0) {
        px(6.0)
    } else if size <= px(200.0) {
        px(8.0)
    } else {
        px(12.0)
    }
}

/// The query size: the display size times the scale factor, rounded up to a size the cover cache keeps.
fn target_px(size: Pixels, scale_factor: f32) -> u32 {
    let wanted = (size.as_f32() * scale_factor).ceil();
    for bucket in [64_u32, 128, 256, 512, 1024] {
        if bucket as f32 >= wanted {
            return bucket;
        }
    }
    1024
}
