//! The two pictures behind the tiles: the character is placed by hand, and both can be dropped or pasted.
mod import;
mod link;
pub(super) mod motion;

use std::path::PathBuf;
use std::time::Duration;

use au_contracts::engine::{HomeIntent, Intent};
use au_contracts::home::{ArtRef, EditOp, Hero, HomeDoc, Idle, LayoutKind, Point as Place, Scene};
use au_contracts::nav::RouteKind;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::{
    App, Context, Div, InteractiveElement as _, ParentElement as _, Pixels, SharedString, Styled as _, Task, div,
    point, px, text,
};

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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Layer {
    Character,
    Background,
}

impl Layer {
    fn other(self) -> Self {
        match self {
            Self::Character => Self::Background,
            Self::Background => Self::Character,
        }
    }
}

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
    fn art(&self, layer: Layer) -> ArtRef {
        match self {
            Self::Saved(art) => art.clone(),
            Self::File(path) => ArtRef::File { path: path.clone() },
            Self::Link(url) => ArtRef::Link {
                url: url.clone(),
                fallback: match layer {
                    Layer::Character => "muse-01",
                    Layer::Background => "dawn-relay",
                }
                .into(),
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
        self.editor.art.cancel_import();
        self.editor.art.forget();
        self.editor.art.chosen = false;
        let message = t!("editor.removed", name = name().as_str());
        self.edit_art(EditOp::SetHero { hero: None }, message, cx);
    }

    pub(super) fn reset_background(&mut self, cx: &mut Context<Self>) {
        self.editor.art.cancel_import();
        let home = self.ui.engine.slices().home.borrow().clone();
        let scene = Scene {
            art: Scene::default().art,
            blur: Scene::default().blur,
            ..home.doc.scene.clone()
        };
        self.edit_art(EditOp::SetScene { scene }, t!("editor.background-reset"), cx);
    }

    pub(super) fn place(&mut self, picture: Picture, layer: Layer, inferred: bool, cx: &mut Context<Self>) {
        self.settle_hero(cx);
        let home = self.ui.engine.slices().home.borrow().clone();
        let art = picture.art(layer);
        let (op, message) = if layer == Layer::Character {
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
                dim: if inferred { old.dim.max(0.25) } else { old.dim },
                // A theme blurs what it came with, such as the cover of the song. A chosen picture is meant to be seen.
                blur: if old.art == art {
                    old.blur
                } else {
                    Scene::default().blur
                },
                art,
                ..old.clone()
            };
            (EditOp::SetScene { scene }, t!("editor.new-background"))
        };
        let sent = self.edit_art(op, message.clone(), cx);
        if !sent {
            // It was there already. There is nothing to undo, but the other choice is still open.
            self.note(message, cx);
        }
        if inferred {
            self.offer(Offer::new(picture, layer.other(), sent), cx);
        }
        if !self.editor.loose && self.ui.nav.current(cx).kind == RouteKind::Home {
            self.toggle(cx);
        }
        self.editor.selected.clear();
        self.editor.art.chosen = layer == Layer::Character;
        cx.notify();
    }

    /// The picture goes to the other plane, and what it had replaced comes back.
    pub(super) fn take_offer(&mut self, offer: Offer, cx: &mut Context<Self>) {
        self.editor.cancel();
        self.editor.art.forget();
        if offer.undo {
            self.ui.engine.dispatch(Intent::Home(HomeIntent::Undo));
        }
        self.place(offer.picture, offer.layer, false, cx);
    }
}
