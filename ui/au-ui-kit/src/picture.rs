//! Pictures from the engine: covers, scenes, art of skins.

use gpui_kit::{Img, SharedString, img};

/// The picture at a `path` of a slice. On a computer and a phone that is a file. In the browser it is only a key, and the
/// bytes come from the engine.
#[cfg(not(target_family = "wasm"))]
pub fn picture(path: impl Into<SharedString>) -> Img {
    img(std::path::PathBuf::from(path.into().as_ref()))
}

#[cfg(target_family = "wasm")]
pub fn picture(path: impl Into<SharedString>) -> Img {
    let path = path.into();
    img(move |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| window.use_asset::<web::Blob>(&path, cx))
}

#[cfg(target_family = "wasm")]
mod web {
    use std::future::Future;
    use std::sync::Arc;

    use au_contracts::engine::{Query, QueryResult};
    use gpui_kit::{App, Asset, Image, ImageCacheError, ImageFormat, RenderImage, SharedString};
    use tokio::sync::oneshot;

    use crate::registry::UiCx;

    /// Asked for once, then kept by GPUI as long as something shows it.
    pub(super) enum Blob {}

    impl Asset for Blob {
        type Source = SharedString;
        type Output = Result<Arc<RenderImage>, ImageCacheError>;

        fn load(path: SharedString, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
            let renderer = cx.svg_renderer();
            let (tell, answer) = oneshot::channel();
            // GPUI wants a future that may leave this thread. An answer of the engine may not, but its result may.
            if let Some(ui) = UiCx::shared(cx) {
                let asked = ui.engine.query(Query::Blob { path: path.to_string() });
                cx.spawn(async move |_| tell.send(asked.await)).detach();
            }
            async move {
                let other = |text: String| ImageCacheError::Asset(text.into());
                let bytes = match answer.await {
                    Ok(Ok(QueryResult::Bytes(bytes))) => bytes,
                    Ok(Ok(_)) => return Err(other(format!("{path} is no picture"))),
                    Ok(Err(error)) => return Err(other(error.message)),
                    Err(_) => return Err(other("the engine is not there".into())),
                };
                let format = format_of(&bytes).ok_or_else(|| other(format!("{path} has an unknown format")))?;
                Image::from_bytes(format, bytes)
                    .to_image_data(renderer)
                    .map_err(|error| other(error.to_string()))
            }
        }
    }

    fn format_of(bytes: &[u8]) -> Option<ImageFormat> {
        match bytes {
            [0x89, b'P', b'N', b'G', ..] => Some(ImageFormat::Png),
            [0xFF, 0xD8, 0xFF, ..] => Some(ImageFormat::Jpeg),
            [b'G', b'I', b'F', b'8', ..] => Some(ImageFormat::Gif),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some(ImageFormat::Webp),
            [b'<', ..] => Some(ImageFormat::Svg),
            _ => None,
        }
    }
}
