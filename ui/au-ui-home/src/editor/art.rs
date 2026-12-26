//! The two pictures behind the tiles: the character is placed by hand, and both can be dropped or pasted.
pub(super) mod motion;

use std::path::{Path, PathBuf};
use std::time::Duration;

use au_contracts::engine::{HomeIntent, Intent, Query, QueryResult};
use au_contracts::home::{ArtProblem, ArtRef, EditOp, Hero, HomeDoc, Idle, LayoutKind, Point as Place, Scene};
use au_contracts::nav::RouteKind;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::{
    App, ClipboardEntry, ClipboardItem, Context, Div, InteractiveElement as _, ParentElement as _, Pixels,
    SharedString, Styled as _, Task, div, point, px, text,
};
use image::{DynamicImage, GenericImageView as _, ImageDecoder as _, ImageFormat, ImageReader};

use super::{
    At, BoxPx, Editor,
    chip::Offer,
    drag::{Source, target},
};
use crate::scene::adjust_hero;
use crate::{Hit, StageArea, area::at, stage::Stage};

/// The wheel is one gesture until it rests this long.
const WHEEL_RESTS: Duration = Duration::from_millis(300);
/// The stage draws nothing larger.
const MOST_BYTES: u64 = 32 << 20;
const LONGEST_SIDE: u32 = 8192;

#[derive(Default)]
pub(super) struct Art {
    pub chosen: bool,
    live: Option<Live>,
    /// What is being dragged over the lobby from outside.
    files: Option<Vec<PathBuf>>,
    work: Option<Task<()>>,
}

/// A character that the engine does not know yet.
struct Live {
    /// What the document said. Once it says something else, the document is right.
    base: Hero,
    hero: Hero,
    sent: bool,
    _rest: Option<Task<()>>,
}

#[derive(Clone)]
pub(super) enum Picture {
    File(String),
    Link(String),
    Saved(ArtRef),
}

impl Picture {
    fn art(&self, character: bool) -> ArtRef {
        match self {
            Self::Saved(art) => art.clone(),
            Self::File(path) => ArtRef::File { path: path.clone() },
            Self::Link(url) => ArtRef::Link {
                url: url.clone(),
                fallback: if character { "muse-01" } else { "dawn-relay" }.into(),
            },
        }
    }
}

impl Art {
    /// The character as it is shown right now.
    pub fn hero(&self, doc: &HomeDoc) -> Option<Hero> {
        let saved = doc.hero.as_ref()?;
        let live = self.live.as_ref().filter(|live| !live.sent || live.base == *saved);
        Some(live.map_or(saved, |live| &live.hero).clone())
    }

    pub fn show(&mut self, doc: &HomeDoc, hero: Hero, rest: Option<Task<()>>) {
        self.live = Some(Live {
            base: doc.hero.clone().unwrap_or_else(|| hero.clone()),
            hero,
            sent: false,
            _rest: rest,
        });
    }

    pub fn cancel_import(&mut self) {
        self.work = None;
    }

    pub fn forget(&mut self) {
        self.live = None;
    }

    fn take_unsent(&mut self) -> Option<Hero> {
        self.live.take_if(|live| !live.sent).map(|live| live.hero)
    }
}

/// Where a character stands that is `saved` at `bounds`, once it is `hero`.
fn standing(hero: &Hero, saved: &Hero, bounds: BoxPx, view: BoxPx) -> BoxPx {
    let ratio = hero.height.clamp(0.05, 16.) / saved.height.clamp(0.05, 16.);
    let size = bounds.size.map(|side| side * ratio);
    let feet = view.origin + point(view.size.width * hero.anchor.x, view.size.height * hero.anchor.y);
    BoxPx {
        origin: point(feet.x - size.width * 0.5, feet.y - size.height),
        size,
    }
}

/// A tile under the pointer comes first.
fn on_character(area: &StageArea, at: At) -> bool {
    target(area, at, false).is_none() && area.hit(at, false) == Some(Hit::Character)
}

fn name() -> SharedString {
    t!("editor.character")
}

impl Editor {
    /// Runs for every frame, so that the character follows the hand and not the engine.
    pub(crate) fn preview(&mut self, doc: &HomeDoc, area: &mut StageArea, cx: &App) {
        if !cx.has_active_drag() {
            self.art.files = None;
        }
        let Some(saved) = &doc.hero else {
            self.art.forget();
            return;
        };
        if self.art.live.as_ref().is_some_and(|l| l.sent && l.base != *saved) {
            self.art.forget();
        }
        if let (Some(live), Some(bounds)) = (&self.art.live, &mut area.character) {
            *bounds = standing(&live.hero, saved, *bounds, area.bounds);
        }
    }

    pub(super) fn over_character(&self, area: &StageArea) -> bool {
        self.pointer.is_some_and(|at| on_character(area, at))
    }

    pub(super) fn holds_character(&self) -> bool {
        self.drag
            .as_ref()
            .is_some_and(|d| d.active && matches!(d.source, Source::Hero(_)))
    }

    /// The wheel may still be turning when the lobby goes away.
    pub(super) fn send_unsent(&mut self, ui: &UiCx) {
        if let Some(hero) = self.art.take_unsent() {
            let op = EditOp::SetHero { hero: Some(hero) };
            ui.engine.dispatch(Intent::Home(HomeIntent::Edit { op }));
        }
    }

    /// Files from outside are over the lobby. `None`: they have left it.
    pub(crate) fn hover_files(&mut self, files: Option<Vec<PathBuf>>) {
        self.art.files = files;
    }

    pub(crate) fn awaits_files(&self, cx: &App) -> bool {
        self.art.files.is_some() && cx.has_active_drag()
    }

    /// What was let go of. GPUI's own `on_drop` misses it when the last thing somebody used was a key.
    pub(crate) fn take_drop(&mut self, cx: &App) -> Option<Vec<PathBuf>> {
        self.art.files.take().filter(|_| cx.has_active_drag())
    }

    pub(super) fn draw_character(&self, doc: &HomeDoc, area: &StageArea, t: &Tokens) -> Option<Div> {
        doc.hero.as_ref()?;
        let view = self.viewport;
        // Many characters are higher than the window. The corners stay where one can see them.
        let frame = area.character?.intersect(&view);
        if frame.is_empty() {
            return None;
        }
        if !self.art.chosen {
            let hover = self.drag.is_none() && self.over_character(area);
            return hover.then(|| {
                at(frame, view)
                    .rounded(px(8.))
                    .border_1()
                    .border_color(t.ink.opacity(0.4))
            });
        }
        Some(
            at(frame, view)
                .debug_selector(|| "editor-character".into())
                .rounded(px(8.))
                .border_2()
                .border_color(t.accent),
        )
    }
}

pub(super) fn drop_hint(t: &Tokens) -> Div {
    div()
        .absolute()
        .inset(px(8.))
        .debug_selector(|| "editor-drop".into())
        .rounded(px(12.))
        .border_1()
        .border_color(t.border_strong)
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .px_4()
                .py_2()
                .rounded(px(12.))
                .border_1()
                .border_color(t.sheet_edge)
                .bg(t.sheet)
                .text_size(px(13.))
                .text_color(t.ink)
                .child(text!(t!("editor.drop"))),
        )
}

impl Stage {
    /// One gesture is one edit, however many steps it had.
    pub(super) fn settle_hero(&mut self, cx: &mut Context<Self>) {
        if self.editor.drag.is_some() {
            return;
        }
        let Some(hero) = self.editor.art.take_unsent() else {
            return;
        };
        let home = self.ui.engine.slices().home.borrow().clone();
        let resized = home.doc.hero.as_ref().is_some_and(|saved| saved.height != hero.height);
        let message = if resized {
            t!("editor.resized", name = name().as_str())
        } else {
            t!("editor.moved", name = name().as_str())
        };
        self.change_hero(&home.doc, hero, message, cx);
    }

    fn change_hero(&mut self, doc: &HomeDoc, hero: Hero, message: SharedString, cx: &mut Context<Self>) {
        // Keep showing it until the engine answers, else it would jump back for a moment.
        self.editor.art.show(doc, hero.clone(), None);
        let op = EditOp::SetHero { hero: Some(hero) };
        if !self.edit_art(op, message, cx) {
            self.editor.art.forget();
        } else if let Some(live) = &mut self.editor.art.live {
            live.sent = true;
        }
        cx.notify();
    }

    fn edit_art(&mut self, op: EditOp, message: SharedString, cx: &mut Context<Self>) -> bool {
        let kind = self.editor.orientation.unwrap_or(LayoutKind::Landscape);
        self.edit(kind, op, message, cx)
    }

    pub(super) fn scale_hero(&mut self, at: At, delta: Pixels, cx: &mut Context<Self>) {
        if delta == px(0.) || self.editor.drag.is_some() {
            return;
        }
        let Some(area) = self.area.clone().filter(|area| on_character(area, at)) else {
            return;
        };
        let home = self.ui.engine.slices().home.borrow().clone();
        let Some(hero) = self.editor.art.hero(&home.doc) else {
            return;
        };
        // A notch of an ordinary wheel is 48 pixels and makes about 6 percent.
        let factor = (delta.as_f32().clamp(-120., 120.) * 0.0012).exp();
        let hero = adjust_hero(&hero, &area, at, at, factor);
        let rest = cx.spawn(async move |stage, cx| {
            cx.background_executor().timer(WHEEL_RESTS).await;
            let _ = stage.update(cx, |stage, cx| stage.settle_hero(cx));
        });
        self.editor.selected.clear();
        self.editor.art.chosen = true;
        self.editor.art.show(&home.doc, hero, Some(rest));
        cx.notify();
    }

    pub(super) fn resize_hero(&mut self, larger: bool, cx: &mut Context<Self>) {
        if self.editor.drag.is_some() {
            return;
        }
        let home = self.ui.engine.slices().home.borrow().clone();
        let Some(mut hero) = self.editor.art.hero(&home.doc) else {
            return;
        };
        let height = (if larger { hero.height * 1.1 } else { hero.height / 1.1 }).clamp(0.05, 16.);
        if height != hero.height {
            hero.height = height;
            self.change_hero(&home.doc, hero, t!("editor.resized", name = name().as_str()), cx);
        }
    }

    pub(super) fn nudge_hero(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.editor.drag.is_some() {
            return;
        }
        let home = self.ui.engine.slices().home.borrow().clone();
        let Some(mut hero) = self.editor.art.hero(&home.doc) else {
            return;
        };
        let (dx, dy) = match key {
            "left" => (-0.01, 0.),
            "right" => (0.01, 0.),
            "up" => (0., -0.01),
            _ => (0., 0.01),
        };
        hero.anchor.x = (hero.anchor.x + dx).clamp(0., 1.);
        hero.anchor.y = (hero.anchor.y + dy).clamp(0., au_home::doc::MAX_FEET);
        let message = t!("editor.moved", name = name().as_str());
        self.change_hero(&home.doc, hero, message, cx);
    }

    /// `false`: nobody is there.
    pub(super) fn mirror_hero(&mut self, cx: &mut Context<Self>) -> bool {
        self.settle_hero(cx);
        let home = self.ui.engine.slices().home.borrow().clone();
        let Some(mut hero) = self.editor.art.hero(&home.doc) else {
            return false;
        };
        if self.editor.drag.is_none() {
            hero.flip = !hero.flip;
            let message = t!("editor.mirrored", name = name().as_str());
            self.change_hero(&home.doc, hero, message, cx);
        }
        true
    }

    pub(super) fn remove_hero(&mut self, cx: &mut Context<Self>) {
        self.editor.cancel();
        self.editor.art.forget();
        self.editor.art.chosen = false;
        let message = t!("editor.removed", name = name().as_str());
        self.edit_art(EditOp::SetHero { hero: None }, message, cx);
    }

    pub(super) fn place(&mut self, picture: Picture, character: bool, offer: bool, cx: &mut Context<Self>) {
        self.settle_hero(cx);
        let home = self.ui.engine.slices().home.borrow().clone();
        let art = picture.art(character);
        let (op, message) = if character {
            let hero = match self.editor.art.hero(&home.doc) {
                Some(mut old) => {
                    if old.art != art {
                        motion::detach(&mut old);
                    }
                    Hero { art, ..old }
                }
                None => Hero {
                    art,
                    anchor: Place { x: 0.4, y: 1. },
                    height: 0.95,
                    flip: false,
                    parallax: 0.05,
                    idle: Idle::Still,
                    reactions: Vec::new(),
                },
            };
            (EditOp::SetHero { hero: Some(hero) }, t!("editor.new-character"))
        } else {
            let old = &home.doc.scene;
            let scene = Scene {
                art,
                dim: old.dim.max(0.25),
                ..old.clone()
            };
            (EditOp::SetScene { scene }, t!("editor.new-background"))
        };
        let sent = self.edit_art(op, message.clone(), cx);
        if !sent {
            // It was there already. There is nothing to undo, but the other choice is still open.
            self.note(message, cx);
        }
        if offer {
            self.offer(Offer::new(picture, !character, sent), cx);
        }
        if !self.editor.loose && self.ui.nav.current(cx).kind == RouteKind::Home {
            self.toggle(cx);
        }
        self.editor.selected.clear();
        self.editor.art.chosen = character;
        cx.notify();
    }

    /// The picture goes to the other plane, and what it had replaced comes back.
    pub(super) fn take_offer(&mut self, offer: Offer, cx: &mut Context<Self>) {
        self.editor.cancel();
        self.editor.art.forget();
        if offer.undo {
            self.ui.engine.dispatch(Intent::Home(HomeIntent::Undo));
        }
        self.place(offer.picture, offer.character, false, cx);
    }

    pub(crate) fn take_files(&mut self, files: &[PathBuf], cx: &mut Context<Self>) {
        let Some(path) = files.iter().find(|path| is_picture(path)).cloned() else {
            self.note(problem(ArtProblem::NotAnImage), cx);
            return;
        };
        let look = cx.background_executor().spawn(async move {
            let clear = clear_corners(&path)?;
            let path = path.to_str().ok_or(ArtProblem::NotFound)?;
            Ok::<_, ArtProblem>((path.to_owned(), clear))
        });
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let seen = look.await;
            let _ = stage.update(cx, |stage, cx| match seen {
                Ok((path, clear)) => stage.place(Picture::File(path), clear, true, cx),
                Err(reason) => stage.note(problem(reason), cx),
            });
        }));
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn choose_character_file(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("editor.replace")),
        });
        let read = cx.background_executor().clone();
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let Ok(Ok(Some(mut paths))) = picker.await else { return };
            let Some(path) = paths.pop() else { return };
            let result = read
                .spawn(async move {
                    clear_corners(&path)?;
                    path.into_os_string().into_string().map_err(|_| ArtProblem::NotFound)
                })
                .await;
            let _ = stage.update(cx, |stage, cx| match result {
                Ok(path) => stage.place(Picture::File(path), true, false, cx),
                Err(reason) => stage.note(problem(reason), cx),
            });
        }));
    }

    pub(super) fn paste_character_link(&mut self, cx: &mut Context<Self>) {
        let read = cx.read_from_clipboard_async();
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let item = read.await.ok().flatten();
            let url = item.as_ref().and_then(|item| {
                item.entries().iter().find_map(|entry| match entry {
                    ClipboardEntry::String(words) => link(words.text()),
                    _ => None,
                })
            });
            let _ = stage.update(cx, |stage, cx| match url {
                Some(url) => stage.take_link(url.to_string(), true, cx),
                None => stage.note(t!("editor.nothing-to-paste"), cx),
            });
        }));
    }

    pub(super) fn paste(&mut self, cx: &mut Context<Self>) {
        // Everywhere but in the browser the answer is there at once.
        let read = cx.read_from_clipboard_async();
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let item = read.await.ok().flatten();
            let _ = stage.update(cx, |stage, cx| stage.take_item(item.as_ref(), cx));
        }));
    }

    fn take_item(&mut self, item: Option<&ClipboardItem>, cx: &mut Context<Self>) {
        let entries = item.map(ClipboardItem::entries).unwrap_or_default();
        for entry in entries {
            match entry {
                ClipboardEntry::ExternalPaths(files) => {
                    self.take_files(files.paths(), cx);
                    return;
                }
                ClipboardEntry::String(words) => {
                    if let Some(link) = link(words.text()) {
                        self.take_link(link.to_owned(), false, cx);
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

    fn take_link(&mut self, link: String, character: bool, cx: &mut Context<Self>) {
        self.note(t!("editor.checking"), cx);
        let answer = self.ui.engine.query(Query::ArtPreview { link });
        self.editor.art.work = Some(cx.spawn(async move |stage, cx| {
            let answer = answer.await;
            let _ = stage.update(cx, |stage, cx| match answer {
                Ok(QueryResult::ArtPreview(Ok(found))) => {
                    stage.place(
                        Picture::Link(found.image_url),
                        character || found.has_alpha,
                        !character,
                        cx,
                    );
                }
                Ok(QueryResult::ArtPreview(Err(reason))) => stage.note(problem(reason), cx),
                _ => stage.note(t!("editor.art-failed"), cx),
            });
        }));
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

fn link(words: &str) -> Option<&str> {
    let words = words.trim();
    let (scheme, rest) = words.split_once("://")?;
    let web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    (web && !rest.is_empty() && !words.contains(char::is_whitespace)).then_some(words)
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
