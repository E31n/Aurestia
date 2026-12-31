//! Page state survives changes to the widget frame. Only the current page can receive input.

use std::time::Duration;

use au_contracts::widget::{Block, Enter};
use au_ui_kit::motion::Preset;
use au_ui_kit::{colour, t};
use gpui_kit::{
    AnyElement, Context, FocusHandle, HoverListenerMode, InteractiveElement as _, IntoElement as _, KeyDownEvent,
    MouseButton, ParentElement as _, ScrollEvent, ScrollHandle, ScrollSource, StatefulInteractiveElement as _,
    Styled as _, Task, TouchPhase, Window, div, point, px,
};

use super::{blend::Phase, handoff::passive, layout, render::Part};

#[derive(Default)]
pub(super) struct Pages {
    focus: Option<FocusHandle>,
    scroll: Option<ScrollHandle>,
    hovered: bool,
    wheel: Wheel,
    timer: Option<Task<()>>,
    outgoing: Option<usize>,
    fade: Phase,
}

/// A wheel notch can arrive in pieces. Precision trackpads and touchscreens
/// can instead provide explicit gesture boundaries, including momentum.
#[derive(Default)]
struct Wheel {
    device: Option<(ScrollSource, bool)>,
    in_gesture: bool,
    last: u64,
    distance: f32,
    moved: bool,
}

impl Wheel {
    fn step(&mut self, event: &ScrollEvent, now: u64) -> Option<isize> {
        if matches!(event.touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            *self = Self::default();
            return None;
        }
        let device = (event.source, event.delta.precise());
        let started = event.touch_phase == TouchPhase::Started;
        if started || self.device != Some(device) || (!self.in_gesture && now.saturating_sub(self.last) >= 200) {
            *self = Self {
                device: Some(device),
                in_gesture: started,
                ..Self::default()
            };
        }
        let delta = event.delta.pixel_delta(px(16.));
        let d = f32::from(if delta.x.abs() > delta.y.abs() {
            delta.x
        } else {
            delta.y
        });
        if d == 0. {
            return None;
        }
        self.last = now;
        if d * self.distance < 0. {
            // Reversing a notched wheel is intentional. A small trackpad
            // bounce at the end of a gesture should not undo a page turn.
            if !self.in_gesture && !event.delta.precise() && event.source == ScrollSource::Pointer {
                self.moved = false;
            }
            self.distance = 0.;
        }
        if self.moved {
            return None;
        }
        self.distance += d;
        let threshold = if event.delta.precise() { 40. } else { 16. };
        if self.distance.abs() < threshold {
            return None;
        }
        self.moved = true;
        Some(if self.distance < 0. { 1 } else { -1 })
    }
}

impl Part {
    fn move_page(&mut self, delta: isize, cx: &mut Context<Self>) {
        let count = self.data.children.len();
        if count != 0 {
            let page = self.data.page.get() as isize;
            let next = (page + delta).clamp(0, count as isize - 1) as usize;
            if next == page as usize {
                return;
            }
            if self.data.style.animate
                && let Some(old) = self.data.children.get(page as usize)
                && matches!(old.node.common.enter, Enter::Fade | Enter::Slide)
                && matches!(&old.node.block, Block::Row { children, .. } | Block::Column { children, .. }
                    | Block::Stack { children } if children.iter().all(passive))
            {
                self.pages.outgoing = Some(page as usize);
                self.pages.fade.start();
            } else {
                self.pages.outgoing = None;
            }
            self.data.page.set(next);
            self.pages.timer = None;
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let direction = match key {
            "up" | "left" | "pageup" | "home" => -1,
            "down" | "right" | "pagedown" | "end" => 1,
            _ => return,
        };
        if matches!(self.data.node.block, Block::Carousel { .. }) {
            let page = self.data.page.get() as isize;
            self.move_page(
                match key {
                    "home" => -page,
                    "end" => self.data.children.len() as isize - 1 - page,
                    _ => direction,
                },
                cx,
            );
        } else if let Some(handle) = &self.pages.scroll {
            let bottom = -handle.max_offset().y;
            let dy = match key {
                "home" => px(0.),
                "end" => bottom,
                "pageup" | "pagedown" => handle.offset().y - handle.bounds().size.height * direction as f32,
                _ => handle.offset().y - self.data.style.px(4.) * direction as f32,
            };
            handle.set_offset(point(px(0.), dy.max(bottom).min(px(0.))));
            cx.notify();
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn wheel(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(step) = self.pages.wheel.step(e, self.ui.engine.mono_ms()) {
            self.move_page(step, cx);
        }
        cx.stop_propagation();
    }

    pub fn pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let data = &self.data;
        let focus = self.pages.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let base = div()
            .id("pages")
            .key_context("AuPages")
            .size_full()
            .relative()
            .track_focus(&focus)
            .tab_index(0)
            .focus_visible(|s| s.border_1().border_color(data.style.tokens.focus))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                // Let the stage route a tap/hold to the child, then keep arrow keys here.
                let focus = focus.clone();
                window.defer(cx, move |window, cx| focus.focus(window, cx));
            });
        let Block::Carousel { every_s, .. } = data.node.block else {
            return base
                .aria_label(t!("blocks.scroll"))
                .flex()
                .flex_col()
                .items_stretch()
                .overflow_y_scroll()
                .track_scroll(self.pages.scroll.get_or_insert_default())
                .on_scroll(|_, _, cx| cx.stop_propagation())
                .children(data.children.iter().map(|child| child.flow(false, true, true)))
                .into_any_element();
        };
        let count = data.children.len();
        let index = data.page.get().min(count.saturating_sub(1));
        data.page.set(index);
        if count > 1 && every_s > 0. && !self.pages.hovered && data.style.animate && window.is_visible() {
            if self.pages.timer.is_none() {
                let delay = Duration::from_secs_f32(every_s.clamp(0.1, 3600.));
                self.pages.timer = Some(cx.spawn(async move |part, cx| {
                    cx.background_executor().timer(delay).await;
                    let _ = part.update(cx, |part, cx| {
                        // Only automatic rotation loops from the last card to the first.
                        let page = part.data.page.get();
                        let step = if page + 1 >= part.data.children.len() {
                            -(page as isize)
                        } else {
                            1
                        };
                        part.move_page(step, cx);
                    });
                }));
            }
        } else {
            self.pages.timer = None;
        }
        let mut base = base
            .aria_label(t!("blocks.carousel"))
            .overflow_hidden()
            .on_scroll(cx.listener(Self::wheel))
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(|part, hovered: &bool, _, cx| {
                part.pages.hovered = *hovered;
                if *hovered {
                    part.pages.timer = None;
                }
                cx.notify();
            }));
        let mut shown = 1.;
        if data.style.animate
            && let Some(old) = self.pages.outgoing.filter(|&page| page != index)
            && let Some(child) = data.children.get(old)
        {
            shown = self.pages.fade.sample("page", Preset::Smooth, window, cx);
            if shown < 1. {
                // Keep the old headline and picture, without the page's press handler.
                let old = &child.view.read(cx).data;
                base = base.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(1. - shown)
                        .p(data.style.px(old.node.common.pad))
                        .child(layout::container(&old.node.block, &old.children, &data.style)),
                );
            }
        }
        if shown >= 1. {
            self.pages.outgoing = None;
        }
        if let Some(child) = data.children.get(index) {
            base = base.child(child.overlay().opacity(shown));
        }
        if count > 1 {
            let u = data.style.unit;
            let dots = (0..count).map(|i| {
                let ink = if i == index {
                    data.style.look.accent
                } else {
                    data.style.look.ink_muted
                };
                div().size(px(u * 0.6)).rounded_full().bg(colour(ink))
            });
            base = base.child(
                div()
                    .absolute()
                    .bottom(px(u * 0.4))
                    .w_full()
                    .flex()
                    .justify_center()
                    .gap(px(u * 0.4))
                    .children(dots),
            );
        }
        base.into_any_element()
    }
}
