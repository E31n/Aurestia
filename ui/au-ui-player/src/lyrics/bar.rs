//! The same practice controls in standalone lyrics and Now Playing.

use au_contracts::audio::Span;
use au_contracts::lyrics::{LyricLine, SyncLevel};
use au_ui_kit::controls::{ButtonVariants as _, Sizable as _, button, icon_button};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::{WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div, px,
    text,
};

use super::LyricsView;
use crate::practice::{Control, Session, timestamp};

pub(super) fn shortcuts(window: &Window, cx: &mut Context<LyricsView>) -> Subscription {
    let handle = window.window_handle();
    let weak = cx.weak_entity();
    cx.intercept_keystrokes(move |event, window, cx| {
        let stroke = &event.keystroke;
        if window.window_handle() != handle || stroke.modifiers.modified() {
            return;
        }
        let (control, delta) = match stroke.key_char.as_deref().unwrap_or(&stroke.key) {
            "[" => (Control::Speed, -1),
            "]" => (Control::Speed, 1),
            "-" => (Control::Pitch, -1),
            "=" => (Control::Pitch, 1),
            _ => return,
        };
        if window.has_focused_input(cx) || window.has_active_dialog(cx) {
            return;
        }
        let _ = weak.update(cx, |view, cx| {
            if let Some(session) = &mut view.practice {
                session.step(control, delta);
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
        });
    })
}

impl LyricsView {
    pub fn start_practice(&mut self, cx: &mut Context<Self>) {
        let play = self.ui.engine.slices().playback.borrow().clone();
        if self.practice.is_none() && play.track.is_some() {
            self.practice = Some(Session::new(self.ui.clone(), &play));
            cx.notify();
        }
    }

    pub(super) fn line_span(&self, line: &LyricLine) -> Span {
        let shift = self.offset_ms.saturating_neg();
        let duration = self.ui.engine.slices().playback.borrow().duration_ms;
        let at = |ms: u32| ms.saturating_add_signed(shift).min(duration);
        Span {
            start_ms: at(line.start_ms),
            end_ms: at(line.end_ms),
        }
    }

    pub(super) fn activate_line(&mut self, index: usize, start: u32, shift: bool, cx: &mut Context<Self>) {
        if self.practice.is_none() {
            self.seek_to_line(start, cx);
            return;
        }
        let Some(line) = self.doc_ptr.as_ref().and_then(|doc| doc.lines.get(index)) else {
            return;
        };
        let span = self.line_span(line);
        if let Some(ms) = self.practice.as_mut().and_then(|p| p.select(index, span, shift)) {
            self.seek_to_line(ms, cx);
        }
        cx.notify();
    }

    pub(super) fn practice_bar(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.practice.as_ref()?;
        let tokens = *Tokens::get(cx);
        let synced = self
            .doc_ptr
            .as_ref()
            .is_some_and(|doc| doc.sync != SyncLevel::None && !doc.lines.is_empty());
        let mut bar = v_flex()
            .w_full()
            .max_w(px(860.0))
            .mx_auto()
            .flex_shrink_0()
            .px_2()
            .py_2()
            .border_t_1()
            .border_color(tokens.border)
            .text_size(px(13.0))
            .gap_1();
        let mut row = h_flex().w_full().flex_wrap().justify_center().gap_2();
        if !synced {
            for (start, id, label) in [
                (true, "practice-start-here", t!("practice.start-here")),
                (false, "practice-end-here", t!("practice.end-here")),
            ] {
                row = row.child(
                    button(id, label)
                        .small()
                        .outline()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(ms) = view.practice.as_mut().and_then(|p| p.mark_now(start)) {
                                view.seek_to_line(ms, cx);
                            }
                            cx.notify();
                        })),
                );
            }
        }
        if let Some((start, end)) = p.start.zip(p.end) {
            row = row
                .child(stepper(
                    Control::Start,
                    t!("practice.start", time = timestamp(start)),
                    cx,
                ))
                .child(stepper(Control::End, t!("practice.end", time = timestamp(end)), cx));
        } else {
            let hint = match p.start {
                Some(ms) => t!("practice.start", time = timestamp(ms)),
                None => t!("practice.select"),
            };
            if synced || p.start.is_some() {
                row = row.child(div().text_color(tokens.ink_muted).child(text!(hint)));
            }
            if synced && p.start.is_some() {
                bar = bar.child(div().text_color(tokens.ink_muted).child(t!("practice.extend")));
            }
        }
        row = row
            .child(stepper(
                Control::Speed,
                t!("practice.speed", value = format!("{:.2}", p.speed)),
                cx,
            ))
            .child(stepper(
                Control::Pitch,
                t!("practice.pitch", value = format!("{:+.0}", p.pitch)),
                cx,
            ))
            .child(
                button("practice-stop", t!("practice.stop"))
                    .small()
                    .ghost()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.practice = None;
                        cx.notify();
                    })),
            );
        Some(bar.child(row).into_any_element())
    }
}

fn stepper(control: Control, label: SharedString, cx: &Context<LyricsView>) -> impl IntoElement {
    let (minus, plus, less, more) = match control {
        Control::Start => (
            "practice-start-minus",
            "practice-start-plus",
            t!("practice.start-earlier"),
            t!("practice.start-later"),
        ),
        Control::End => (
            "practice-end-minus",
            "practice-end-plus",
            t!("practice.end-earlier"),
            t!("practice.end-later"),
        ),
        Control::Speed => (
            "practice-slower",
            "practice-faster",
            t!("practice.slower"),
            t!("practice.faster"),
        ),
        Control::Pitch => (
            "practice-lower",
            "practice-higher",
            t!("practice.lower"),
            t!("practice.higher"),
        ),
    };
    let step = |delta| {
        cx.listener(move |view, _: &gpui_kit::ClickEvent, _, cx| {
            if let Some(p) = &mut view.practice {
                p.step(control, delta);
                cx.notify();
            }
        })
    };
    h_flex()
        .flex_shrink_0()
        .child(icon_button(minus, IconName::Minus, less).on_click(step(-1)))
        .child(div().font_features(crate::now_playing::tabular()).child(text!(label)))
        .child(icon_button(plus, IconName::Add, more).on_click(step(1)))
}
