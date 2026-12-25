//! There is only one undo target. The hover delay belongs to the chip, not to the document.
use au_contracts::engine::{HomeIntent, Intent};
use au_ui_kit::{Tokens, t};
use gpui_kit::{
    AccessibleAction, AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, div, point, px, size, text,
};
use std::time::Duration;

use super::{At, BoxPx, Editor};
use crate::{area::at, stage::Stage};

pub(super) struct Chip {
    message: SharedString,
    pub bounds: Option<BoxPx>,
    hover: bool,
    timer: Option<Task<()>>,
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
        self.editor.drag = None;
        self.editor.chip = None;
        self.editor.announcement = Some(if redo { t!("editor.redone") } else { t!("editor.undone") });
        self.ui
            .engine
            .dispatch(Intent::Home(if redo { HomeIntent::Redo } else { HomeIntent::Undo }));
        cx.notify();
    }

    pub(super) fn show_chip(&mut self, message: SharedString, cx: &mut Context<Self>) {
        self.editor.announcement = Some(message.clone());
        self.editor.chip = Some(Chip {
            message,
            bounds: None,
            hover: false,
            timer: Some(expire(cx)),
        });
        cx.notify();
    }
}

impl Editor {
    pub(super) fn on_chip(&self, p: At) -> bool {
        self.chip
            .as_ref()
            .and_then(|c| c.bounds)
            .is_some_and(|r| r.contains(&p))
    }

    pub(super) fn hover_chip(&mut self, p: At, cx: &mut Context<Stage>) {
        let over = self.on_chip(p);
        if let Some(chip) = &mut self.chip
            && over != chip.hover
        {
            chip.hover = over;
            chip.timer = if over { None } else { Some(expire(cx)) };
            cx.notify();
        }
    }

    pub(super) fn draw_chip(&mut self, avoid: &[BoxPx], cx: &mut Context<Stage>) -> Option<AnyElement> {
        let chip = self.chip.as_mut()?;
        let v = self.viewport;
        let width = px(94. + chip.message.chars().count() as f32 * 7.).min(v.size.width - px(16.));
        let height = px(44.);
        chip.bounds = None;
        for y in [
            v.bottom() - height - px(12.),
            v.origin.y + px(12.),
            v.center().y - height / 2.,
        ] {
            for x in [v.origin.x + px(12.), v.right() - width - px(12.)] {
                let b = BoxPx {
                    origin: point(x, y),
                    size: size(width, height),
                };
                if !avoid.iter().any(|r| r.intersects(&b)) {
                    chip.bounds = Some(b);
                    break;
                }
            }
            if chip.bounds.is_some() {
                break;
            }
        }
        let b = chip.bounds?;
        let page = cx.weak_entity();
        let t = *Tokens::get(cx);
        let undo = t!("editor.undo");
        Some(
            at(b, v)
                .id("editor-undo")
                .debug_selector(|| "editor-undo".into())
                .role(Role::Button)
                .aria_label(format!("{} · {}", chip.message, undo))
                .aria_keyshortcuts("Control+Z")
                .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                    let _ = page.update(cx, |s, cx| s.history(false, cx));
                })
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .rounded(px(12.))
                .shadow_md()
                .bg(if chip.hover { t.surface_raised } else { t.surface })
                .border_1()
                .border_color(t.border)
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(t.ink)
                .child(
                    div()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(text!(chip.message.clone())),
                )
                .child(div().text_color(t.accent).child(text!(undo)))
                .into_any_element(),
        )
    }
}
