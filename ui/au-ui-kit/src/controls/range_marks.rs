//! The two ends of a selection, over a seek bar that still handles presses between them.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui_kit::base::LayoutDirection;
use gpui_kit::{
    AccessibleAction, App, Bounds, FocusHandle, FontFeatures, HitboxBehavior, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Orientation, ParentElement as _, Pixels,
    Point, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _,
    TouchDragEvent, TouchPhase, Window, canvas, div, fill, point, px, relative, size,
};

use crate::theme::Tokens;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeHandle {
    Start,
    End,
}

use RangeHandle::{End, Start};

type Moved = Rc<dyn Fn(RangeHandle, f64, bool, &mut App)>;

#[derive(IntoElement)]
pub struct RangeMarks {
    id: &'static str,
    shares: [f64; 2],
    labels: [SharedString; 2],
    min_share: f64,
    step: f64,
    time: Box<dyn Fn(f64) -> SharedString>,
    moved: Option<Moved>,
}

/// Without a move listener only the parts outside the selection are dimmed.
pub fn range_marks(id: &'static str, (from, to): (f64, f64), labels: [SharedString; 2], min_share: f64) -> RangeMarks {
    let min_share = min_share.clamp(0.0, 1.0);
    let to = to.clamp(min_share, 1.0);
    RangeMarks {
        id,
        shares: [from.clamp(0.0, to - min_share), to],
        labels,
        min_share,
        step: 0.01,
        time: Box::new(|share| format!("{:.1}%", 100.0 * share).into()),
        moved: None,
    }
}

impl RangeMarks {
    pub fn step(mut self, share: f64) -> Self {
        self.step = share;
        self
    }

    pub fn time(mut self, format: impl Fn(f64) -> SharedString + 'static) -> Self {
        self.time = Box::new(format);
        self
    }

    pub fn on_move(mut self, moved: impl Fn(RangeHandle, f64, bool, &mut App) + 'static) -> Self {
        self.moved = Some(Rc::new(moved));
        self
    }

    fn handle(
        &self,
        which: RangeHandle,
        rtl: bool,
        focus: &FocusHandle,
        tokens: Tokens,
        moved: &Moved,
    ) -> impl IntoElement + use<> {
        let i = which as usize;
        let value = self.shares[i];
        let (low, high) = self.limits(which);
        let step = if rtl { -self.step } else { self.step };
        let change = moved.clone();
        let step_by = |delta: f64| {
            let change = moved.clone();
            move |_: Option<&gpui_kit::accesskit::ActionData>, _: &mut Window, cx: &mut App| {
                change(which, (value + delta).clamp(low, high), true, cx);
            }
        };
        let current = Cell::new(value);
        div()
            .id((self.id, i))
            .test_support()
            .absolute()
            .top_0()
            .left(relative(physical(value, rtl)))
            .ml(px(-12.0))
            .w(px(24.0))
            .h_full()
            .flex()
            .justify_center()
            .occlude()
            .cursor_col_resize()
            // Keep the window's seek and volume shortcuts off these arrows.
            .key_context("Input mode=range")
            .track_focus(focus)
            .tab_index(0)
            .role(Role::Slider)
            .aria_label(self.labels[i].clone())
            .aria_value((self.time)(value))
            .aria_numeric_value(value)
            .aria_numeric_value_step(self.step)
            .aria_orientation(Orientation::Horizontal)
            .on_a11y_action(AccessibleAction::Increment, step_by(self.step))
            .on_a11y_action(AccessibleAction::Decrement, step_by(-self.step))
            .aria_min_numeric_value(low)
            .aria_max_numeric_value(high)
            .rounded(px(6.0))
            .focus_visible(move |style| style.bg(tokens.focus.opacity(0.2)))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                let step = if event.keystroke.modifiers.shift {
                    step * 10.0
                } else {
                    step
                };
                let next = match event.keystroke.key.as_str() {
                    "left" => current.get() - step,
                    "right" => current.get() + step,
                    "home" => low,
                    "end" => high,
                    _ => return,
                };
                current.set(next.clamp(low, high));
                change(which, current.get(), true, cx);
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(div().w(px(6.0)).h_full().rounded_full().bg(tokens.accent_fill()))
    }

    fn limits(&self, which: RangeHandle) -> (f64, f64) {
        match which {
            Start => (0.0, self.shares[1] - self.min_share),
            End => ((self.shares[0] + self.min_share).min(1.0), 1.0),
        }
    }
}

#[derive(Clone, Copy)]
struct Drag {
    which: RangeHandle,
    origin: Point<Pixels>,
    share: f64,
    limits: (f64, f64),
}

#[derive(Clone)]
struct Gesture {
    focus: [FocusHandle; 2],
    drag: Rc<Cell<Option<Drag>>>,
}

fn physical(share: f64, rtl: bool) -> f32 {
    if rtl { 1.0 - share as f32 } else { share as f32 }
}

impl RenderOnce for RangeMarks {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let rtl = LayoutDirection::global(cx).is_rtl();
        let [a, b] = self.shares.map(|share| physical(share, rtl));
        let tokens = *Tokens::get(cx);
        let opacity = if self.moved.is_some() { 0.65 } else { 0.35 };
        let shade = tokens.background.opacity(opacity);
        let mut root = div()
            .id(self.id)
            .test_support()
            .absolute()
            .inset_0()
            .child(shading(a, b, shade));
        let Some(moved) = self.moved.clone() else {
            return root;
        };
        let gesture = window
            .use_keyed_state(self.id, cx, |_, cx| Gesture {
                focus: [cx.focus_handle().tab_stop(true), cx.focus_handle().tab_stop(true)],
                drag: Rc::default(),
            })
            .read(cx)
            .clone();
        let view = window.current_view();
        for which in [Start, End] {
            root = root.child(self.handle(which, rtl, &gesture.focus[which as usize], tokens, &moved));
        }

        if let Some(drag) = gesture.drag.get() {
            static TABULAR: LazyLock<FontFeatures> =
                LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
            let value = self.shares[drag.which as usize];
            let share = physical(value, rtl);
            root = root.child(
                div()
                    .absolute()
                    .left(relative(share))
                    .ml(px(if share < 0.15 {
                        -8.0
                    } else if share > 0.85 {
                        -72.0
                    } else {
                        -40.0
                    }))
                    .top(px(-28.0))
                    .w(px(80.0))
                    .h(px(22.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .bg(tokens.surface_raised)
                    .text_color(tokens.ink)
                    .text_size(px(12.0))
                    .font_features(TABULAR.clone())
                    .child((self.time)(value)),
            );
        }

        let input = canvas(
            |bounds, window, _| window.insert_hitbox(bounds.dilate(px(12.0)), HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                let width = bounds.size.width.max(px(1.0));
                let drag = gesture.drag;
                let active = drag.clone();
                let begin = Rc::new(move |pos: Point<Pixels>, window: &mut Window, cx: &mut App| {
                    if !hitbox.is_hovered_at(pos, window) || pos.y < bounds.top() || pos.y > bounds.bottom() {
                        return false;
                    }
                    // On long songs both targets can cover the pointer.
                    let distance = |u: f32| f32::from(pos.x - bounds.left() - width * u).abs();
                    let (left, right) = (distance(a), distance(b));
                    if left.min(right) > 12.0 {
                        return false;
                    }
                    let which = if left <= right { Start } else { End };
                    gesture.focus[which as usize].focus(window, cx);
                    active.set(Some(Drag {
                        which,
                        origin: pos,
                        share: self.shares[which as usize],
                        limits: self.limits(which),
                    }));
                    cx.notify(view);
                    window.prevent_default();
                    true
                });
                let touch = drag.clone();
                let update = Rc::new(move |pos: Point<Pixels>, finished: bool, cx: &mut App| {
                    let Some(start) = drag.get() else { return };
                    let delta = f64::from((pos.x - start.origin.x) / width);
                    let share = start.share + if rtl { -delta } else { delta };
                    if finished {
                        drag.set(None);
                        cx.notify(view);
                    }
                    moved(start.which, share.clamp(start.limits.0, start.limits.1), finished, cx);
                    cx.stop_propagation();
                });
                let press = begin.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase.bubble() && event.button == MouseButton::Left && press(event.position, window, cx) {
                        cx.stop_propagation();
                    }
                });
                let moving = update.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() && event.pressed_button == Some(MouseButton::Left) {
                        moving(event.position, false, cx);
                    }
                });
                let release = update.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() && event.button == MouseButton::Left {
                        release(event.position, true, cx);
                    }
                });
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if !phase.bubble() {
                        return;
                    }
                    if event.phase == TouchPhase::Started
                        && (window.default_prevented() || !begin(event.start_position, window, cx))
                    {
                        return;
                    }
                    if touch.get().is_none_or(|start| start.origin != event.start_position) {
                        return;
                    }
                    let ended = matches!(event.phase, TouchPhase::Ended | TouchPhase::Cancelled);
                    let pos = if event.phase == TouchPhase::Cancelled {
                        event.start_position
                    } else {
                        event.position
                    };
                    update(pos, ended, cx);
                });
            },
        )
        .absolute()
        .inset_0();
        root.child(input)
    }
}

fn shading(a: f32, b: f32, shade: gpui_kit::Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, _, window, _| {
            for (start, end) in [(0.0, a.min(b)), (a.max(b), 1.0)] {
                if end > start {
                    let rect = Bounds {
                        origin: point(bounds.left() + bounds.size.width * start, bounds.top()),
                        size: size(bounds.size.width * (end - start), bounds.size.height),
                    };
                    window.paint_quad(fill(rect, shade));
                }
            }
        },
    )
    .absolute()
    .inset_0()
}
