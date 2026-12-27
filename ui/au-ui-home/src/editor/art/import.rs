//! Only untargeted drops and pastes infer the layer from transparency.
use std::path::{Path, PathBuf};

use au_contracts::engine::{Query, QueryResult};
use au_contracts::home::{ArtPreview, ArtProblem};
use au_ui_kit::{UiCx, t};
use gpui_kit::{ClipboardEntry, ClipboardItem, Context, SharedString};
use image::{DynamicImage, GenericImageView as _, ImageDecoder as _, ImageFormat, ImageReader};

use super::{Layer, MOST_BYTES, Picture, Stage};

const LONGEST_SIDE: u32 = 8192;

impl Stage {
    fn import_picture(&mut self, picture: Picture, target: Option<Layer>, clear: bool, cx: &mut Context<Self>) {
        let layer = target.unwrap_or(if clear { Layer::Character } else { Layer::Background });
        self.place(picture, layer, target.is_none(), cx);
    }

    pub(crate) fn take_files(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        let target = match self.editor.bars.menu {
            Some(crate::editor::bar::Menu::Art(layer)) => {
                self.dismiss_menu(cx);
                Some(layer)
            }
            _ => None,
        };
        self.import_files(files, target, cx);
    }

    fn import_files(&mut self, files: &[PathBuf], target: Option<Layer>, cx: &mut Context<Self>) {
        let Some(path) = files.iter().find(|path| is_picture(path)).cloned() else {
            self.note(problem(ArtProblem::NotAnImage), cx);
            return;
        };
        self.import_file(path, target, cx);
    }

    fn import_file(&mut self, path: PathBuf, target: Option<Layer>, cx: &mut Context<Self>) {
        let look = cx.background_executor().spawn(async move {
            let clear = clear_corners(&path)?;
            let path = path.into_os_string().into_string().map_err(|_| ArtProblem::NotFound)?;
            Ok::<_, ArtProblem>((path, clear))
        });
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let seen = look.await;
            let _ = stage.update(cx, |stage, cx| match seen {
                Ok((path, clear)) => stage.import_picture(Picture::File(path), target, clear, cx),
                Err(reason) => stage.note(problem(reason), cx),
            });
        }));
    }

    #[cfg(not(target_family = "wasm"))]
    pub(in crate::editor) fn choose_art_file(&mut self, layer: Layer, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(match layer {
                Layer::Character => t!("editor.replace"),
                Layer::Background => t!("editor.choose-background"),
            }),
        });
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let Ok(Ok(Some(mut paths))) = picker.await else { return };
            let Some(path) = paths.pop() else { return };
            let _ = stage.update(cx, |stage, cx| stage.import_file(path, Some(layer), cx));
        }));
    }

    pub(in crate::editor) fn paste(&mut self, target: Option<Layer>, cx: &mut Context<Self>) {
        let read = cx.read_from_clipboard_async();
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let item = read.await.ok().flatten();
            let _ = stage.update(cx, |stage, cx| stage.take_item(item.as_ref(), target, cx));
        }));
    }

    fn take_item(&mut self, item: Option<&ClipboardItem>, target: Option<Layer>, cx: &mut Context<Self>) {
        let entries = item.map(ClipboardItem::entries).unwrap_or_default();
        for entry in entries {
            match entry {
                ClipboardEntry::ExternalPaths(files) => {
                    self.import_files(files.paths(), target, cx);
                    return;
                }
                ClipboardEntry::String(words) => {
                    if let Some(link) = link(words.text()) {
                        self.take_link(link.to_owned(), target, cx);
                        return;
                    }
                }
                ClipboardEntry::Image(_) => {}
            }
        }
        let message = if entries.iter().any(|entry| matches!(entry, ClipboardEntry::Image(_))) {
            t!("editor.save-first")
        } else {
            t!("editor.nothing-to-paste")
        };
        self.note(message, cx);
    }

    fn take_link(&mut self, link: String, target: Option<Layer>, cx: &mut Context<Self>) {
        self.note(t!("editor.checking"), cx);
        let answer = preview(&self.ui, link);
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let answer = answer.await;
            let _ = stage.update(cx, |stage, cx| match answer {
                Ok(found) => {
                    stage.import_picture(Picture::Link(found.image_url), target, found.has_alpha, cx);
                }
                Err(message) => stage.note(message, cx),
            });
        }));
    }
}

pub(super) fn preview(ui: &UiCx, link: String) -> impl Future<Output = Result<ArtPreview, SharedString>> + use<> {
    let answer = ui.engine.query(Query::ArtPreview { link });
    async move {
        match answer.await {
            Ok(QueryResult::ArtPreview(result)) => result.map_err(problem),
            _ => Err(t!("editor.art-failed")),
        }
    }
}

fn problem(reason: ArtProblem) -> SharedString {
    match reason {
        ArtProblem::Offline => t!("editor.art-offline"),
        ArtProblem::NotAnImage => t!("editor.art-not-an-image"),
        ArtProblem::TooLarge => t!("editor.art-too-large"),
        ArtProblem::Blocked => t!("editor.art-blocked"),
        ArtProblem::NotFound => t!("editor.art-not-found"),
        _ => t!("editor.art-failed"),
    }
}

pub(super) fn link(words: &str) -> Option<&str> {
    let words = words.trim();
    let (scheme, rest) = words.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    let host = rest.split(['/', '?', '#']).next()?;
    (web && !host.is_empty() && !words.contains(char::is_whitespace)).then_some(words)
}

fn is_picture(path: &Path) -> bool {
    let kind = path.extension().and_then(|kind| kind.to_str()).unwrap_or_default();
    ["png", "jpg", "jpeg", "webp", "gif"]
        .iter()
        .any(|known| kind.eq_ignore_ascii_case(known))
}

/// Somebody who was cut out leaves the corners empty, but may be cut off below and fill the lower two.
fn clear_corners(path: &Path) -> Result<bool, ArtProblem> {
    let file = std::fs::metadata(path).map_err(|_| ArtProblem::NotFound)?;
    if !file.is_file() {
        return Err(ArtProblem::NotAnImage);
    }
    if file.len() > MOST_BYTES {
        return Err(ArtProblem::TooLarge);
    }
    let reader = ImageReader::open(path)
        .and_then(|reader| reader.with_guessed_format())
        .map_err(|_| ArtProblem::NotFound)?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)
    ) {
        return Err(ArtProblem::NotAnImage);
    }
    let decoder = reader.into_decoder().map_err(|_| ArtProblem::NotAnImage)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 {
        return Err(ArtProblem::NotAnImage);
    }
    if w.max(h) > LONGEST_SIDE {
        return Err(ArtProblem::TooLarge);
    }
    if !decoder.color_type().has_alpha() {
        return Ok(false);
    }
    let image = DynamicImage::from_decoder(decoder).map_err(|_| ArtProblem::NotAnImage)?;
    let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
    let clear = corners.iter().filter(|(x, y)| image.get_pixel(*x, *y)[3] < 16).count();
    Ok(clear >= 2)
}
