//! There is only one undo target. The hover delay belongs to the chip, not to the document.
use au_contracts::engine::{HomeIntent, Intent};
use au_ui_kit::{Tokens, t};
use gpui_kit::{
    AccessibleAction, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, div, point, px, size, text,
};
use std::time::Duration;

use super::{
    At, BoxPx, Editor,
    art::{Layer, Picture},
};
use crate::{area::at, stage::Stage};

pub(super) struct Chip {
    message: SharedString,
    pub bounds: Option<BoxPx>,
    /// Else it only says something, and a press puts it away.
    undo: bool,
    offer: Option<Offer>,
    hover: bool,
    timer: Option<Task<()>>,
}

/// The same picture on the other plane.
pub(super) struct Offer {
    pub picture: Picture,
    pub layer: Layer,
    /// Placing it was an edit, which has to go first.
    pub undo: bool,
    bounds: Option<BoxPx>,
}

impl Offer {
    pub fn new(picture: Picture, layer: Layer, undo: bool) -> Self {
        Self {
            picture,
            layer,
            undo,
            bounds: None,
        }
    }

    fn label(&self) -> SharedString {
        match self.layer {
            Layer::Character => t!("editor.use-character"),
            Layer::Background => t!("editor.use-background"),
        }
    }
}

impl Chip {
    fn place(&mut self, v: BoxPx, avoid: &[BoxPx]) -> Option<(BoxPx, Option<BoxPx>)> {
        let letters = |words: &str| words.chars().count() as f32 * 7.;
        let frame = if self.undo { 94. } else { 28. };
        let width = px(frame + letters(&self.message)).min(v.size.width - px(16.));
        let height = px(44.);
        let gap = px(8.);
        let other = self.offer.as_ref().map(|offer| px(30. + letters(&offer.label())));
        // Side by side, or one above the other on a phone.
        let stacked = other.is_some_and(|other| width + gap + other > v.size.width - px(24.));
        let whole = match other {
            Some(other) if stacked => size(width.max(other), height * 2. + gap),
            Some(other) => size(width + gap + other, height),
            None => size(width, height),
        };
        self.bounds = None;
        if let Some(offer) = &mut self.offer {
            offer.bounds = None;
        }
        let mut place = None;
        for y in [
            v.bottom() - whole.height - px(12.),
            v.origin.y + px(12.),
            v.center().y - whole.height / 2.,
        ] {
            for x in [v.origin.x + px(12.), v.right() - whole.width - px(12.)] {
                let b = BoxPx {
                    origin: point(x, y),
                    size: whole,
                };
                if !avoid.iter().any(|r| r.intersects(&b)) {
                    place = Some(b);
                    break;
                }
            }
            if place.is_some() {
                break;
            }
        }
        let place = place?;
        let mut b = BoxPx {
            origin: place.origin,
            size: size(width, height),
        };
        if stacked {
            b.origin.y += height + gap;
        }
        self.bounds = Some(b);
        let offer = other.map(|width| BoxPx {
            origin: if stacked {
                place.origin
            } else {
                point(b.right() + gap, b.origin.y)
            },
            size: size(width, height),
        });
        Some((b, offer))
    }

    pub fn boxes(&self) -> impl Iterator<Item = BoxPx> {
        let offer = self.offer.as_ref().and_then(|offer| offer.bounds);
        self.bounds.into_iter().chain(offer)
    }
}

fn expire(cx: &mut Context<Stage>) -> Task<()> {
    cx.spawn(async move |stage, cx| {
        cx.background_executor().timer(Duration::from_secs(4)).await;
        let _ = stage.update(cx, |stage, cx| {
            stage.editor.chip = None;
            cx.notify();
        });
    })
}

impl Stage {
    pub(super) fn history(&mut self, redo: bool, cx: &mut Context<Self>) {
        self.settle_hero(cx);
        self.editor.cancel();
        self.editor.art.forget();
        self.editor.chip = None;
        self.editor.announcement = Some(if redo { t!("editor.redone") } else { t!("editor.undone") });
        self.ui
            .engine
            .dispatch(Intent::Home(if redo { HomeIntent::Redo } else { HomeIntent::Undo }));
        cx.notify();
    }

    pub(super) fn show_chip(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.put_chip(message, true, cx);
    }

    /// Nothing was changed, so there is nothing to undo.
    pub(super) fn note(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.put_chip(message, false, cx);
    }

    fn put_chip(&mut self, message: SharedString, undo: bool, cx: &mut Context<Self>) {
        self.editor.announcement = Some(message.clone());
        self.editor.chip = Some(Chip {
            message,
            bounds: None,
            undo,
            offer: None,
            hover: false,
            timer: Some(expire(cx)),
        });
        cx.notify();
    }

    pub(super) fn offer(&mut self, offer: Offer, cx: &mut Context<Self>) {
        if let Some(chip) = &mut self.editor.chip {
            chip.offer = Some(offer);
            cx.notify();
        }
    }

    fn accept_offer(&mut self, cx: &mut Context<Self>) {
        if let Some(offer) = self.editor.chip.take().and_then(|chip| chip.offer) {
            self.take_offer(offer, cx);
        }
    }

    pub(super) fn press_chip(&mut self, p: At, cx: &mut Context<Self>) -> bool {
        let Some(chip) = &self.editor.chip else { return false };
        let undo = chip.undo;
        let on = |b: Option<BoxPx>| b.is_some_and(|b| b.contains(&p));
        if on(chip.offer.as_ref().and_then(|offer| offer.bounds)) {
            self.accept_offer(cx);
        } else if !on(chip.bounds) {
            return false;
        } else if undo {
            self.history(false, cx);
        } else {
            self.editor.chip = None;
            cx.notify();
        }
        true
    }
}

impl Editor {
    pub(super) fn hover_chip(&mut self, p: At, cx: &mut Context<Stage>) {
        if let Some(chip) = &mut self.chip {
            let over = chip.boxes().any(|b| b.contains(&p));
            if over != chip.hover {
                chip.hover = over;
                chip.timer = if over { None } else { Some(expire(cx)) };
                cx.notify();
            }
        }
    }

    pub(super) fn draw_chip(&mut self, avoid: &[BoxPx], cx: &mut Context<Stage>) -> Vec<AnyElement> {
        let Some(chip) = self.chip.as_mut() else {
            return Vec::new();
        };
        let v = self.viewport;
        let Some((b, offer_box)) = chip.place(v, avoid) else {
            return Vec::new();
        };
        let page = cx.weak_entity();
        let t = *Tokens::get(cx);
        let pill = |b: BoxPx| {
            at(b, v)
                .flex()
                .items_center()
                .px_3()
                .rounded(px(12.))
                .shadow_md()
                .bg(if chip.hover { t.surface_raised } else { t.surface })
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(t.ink)
        };
        let message = div()
            .overflow_hidden()
            .whitespace_nowrap()
            .child(text!(chip.message.clone()));
        let mut drawn = Vec::new();
        if chip.undo {
            let undo = t!("editor.undo");
            let page = page.clone();
            drawn.push(
                pill(b)
                    .justify_between()
                    .id("editor-undo")
                    .debug_selector(|| "editor-undo".into())
                    .role(Role::Button)
                    .aria_label(format!("{} · {}", chip.message, undo))
                    .aria_keyshortcuts("Control+Z")
                    .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                        let _ = page.update(cx, |s, cx| s.history(false, cx));
                    })
                    .child(message)
                    .child(div().text_color(t.accent).child(text!(undo)))
                    .into_any_element(),
            );
        } else {
            drawn.push(
                pill(b)
                    .id("editor-note")
                    .debug_selector(|| "editor-note".into())
                    .role(Role::Note)
                    .aria_label(chip.message.clone())
                    .child(message)
                    .into_any_element(),
            );
        }
        if let (Some(offer), Some(b)) = (&chip.offer, offer_box) {
            let label = offer.label();
            drawn.push(
                pill(b)
                    .justify_center()
                    .whitespace_nowrap()
                    .id("editor-offer")
                    .debug_selector(|| "editor-offer".into())
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                        let _ = page.update(cx, |s, cx| s.accept_offer(cx));
                    })
                    .child(text!(label))
                    .into_any_element(),
            );
            if let Some(offer) = &mut chip.offer {
                offer.bounds = Some(b);
            }
        }
        drawn
    }
}
