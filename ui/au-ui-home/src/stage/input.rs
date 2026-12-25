//! Route pointer gestures against the same placements the editor sees. The editor gets first refusal.

use std::time::Duration;

use au_contracts::nav::RouteKind;
use gpui_kit::{
    Context, DispatchPhase, Div, InteractiveElement as _, LongPressEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, ScrollEvent, ScrollSource, Styled as _, Subscription, Task,
    TouchPhase, Window, canvas, px,
};

use super::Stage;
use crate::Hit;
use crate::tile::PressKind;

#[derive(Default)]
pub(super) struct Input {
    down: Option<(String, Point<Pixels>)>,
    hold: Option<Task<()>>,
    tap: Option<(String, Task<()>)>,
}

impl Input {
    fn cancel_hold(&mut self) {
        self.down = None;
        self.hold = None;
    }
}

pub(super) fn restore_key(window: &Window, cx: &mut Context<Stage>) -> Subscription {
    let handle = window.window_handle();
    let page = cx.weak_entity();
    cx.intercept_keystrokes(move |_, window, cx| {
        if window.window_handle() == handle {
            let _ = page.update(cx, |stage, cx| {
                if stage.hidden && stage.ui.nav.current(cx).kind == RouteKind::Home {
                    stage.set_hidden(false, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        }
    })
}

impl Stage {
    fn target(&self, at: Point<Pixels>, touch: bool) -> Option<&str> {
        match self.area.as_ref()?.hit(at, touch)? {
            Hit::Tile { id, .. } => Some(id),
            _ => None,
        }
    }

    fn down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.input.cancel_hold();
        if self.hidden {
            self.set_hidden(false, cx);
            cx.stop_propagation();
            return;
        }
        let Some(id) = self
            .target(e.position, window.last_input_was_touch())
            .map(str::to_owned)
        else {
            if let Some(area) = &self.area
                && self.scene.down(area, e, &self.ui, window, cx)
            {
                cx.notify();
                cx.stop_propagation();
            }
            return;
        };
        let Some(body) = self.tiles.get(&id) else { return };
        body.read(cx).focus.clone().focus(window, cx);
        if e.button == MouseButton::Right {
            body.read(cx).activate(PressKind::Hold, Some(e.position));
        } else {
            let at = e.position;
            if e.click_count == 2 && self.input.tap.as_ref().is_some_and(|(first, _)| first == &id) {
                self.input.tap = None;
            }
            self.input.down = Some((id.clone(), at));
            self.input.hold = Some(cx.spawn(async move |page, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                let _ = page.update(cx, |stage, cx| {
                    if let Some(body) = stage.tiles.get(&id)
                        && body.read(cx).activate(PressKind::Hold, Some(at))
                    {
                        stage.input.down = None;
                    }
                });
            }));
        }
        cx.stop_propagation();
    }

    fn up(&mut self, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.input.hold = None;
        let Some((id, at)) = self.input.down.take() else {
            if self.scene.up(e.position, &self.ui) {
                cx.notify();
                cx.stop_propagation();
            }
            return;
        };
        if self.target(e.position, window.last_input_was_touch()) != Some(id.as_str()) {
            return;
        }
        let Some(body) = self.tiles.get(&id) else { return };
        let tile = body.read(cx);
        if !tile.double(at) {
            tile.activate(PressKind::Tap, Some(at));
        } else if e.click_count == 2 {
            tile.activate(PressKind::Double, Some(at));
        } else {
            let weak = body.downgrade();
            let task = cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let _ = weak.update(cx, |body, _| body.activate(PressKind::Tap, Some(at)));
            });
            self.input.tap = Some((id, task));
        }
        cx.stop_propagation();
    }
}

pub(super) fn listen(root: Div, cx: &Context<Stage>) -> Div {
    let page = cx.weak_entity();
    let long_press = canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.phase != TouchPhase::Started {
                    return;
                }
                let _ = page.update(cx, |stage, cx| {
                    if !stage.hidden
                        && let Some(area) = &stage.area
                        && stage.scene.hold(area, e.start_position, &stage.ui)
                    {
                        cx.notify();
                        window.prevent_default();
                        cx.stop_propagation();
                    } else if !stage.hidden
                        && let Some(id) = stage.target(e.start_position, true)
                        && let Some(tile) = stage.tiles.get(id)
                        && tile.read(cx).activate(PressKind::Hold, Some(e.start_position))
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0();
    root.child(long_press)
        .on_mouse_down(MouseButton::Left, cx.listener(Stage::down))
        .on_mouse_down(MouseButton::Right, cx.listener(Stage::down))
        .on_mouse_up(MouseButton::Left, cx.listener(Stage::up))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|stage, _, _, _| {
                stage.input.cancel_hold();
                stage.scene.cancel();
            }),
        )
        .on_mouse_move(cx.listener(|stage, e: &MouseMoveEvent, _, cx| {
            let hover = !stage.hidden
                && stage
                    .area
                    .as_ref()
                    .is_some_and(|area| stage.scene.hover(area, e.position, &stage.ui));
            if stage.scene.pointer(e.position, &stage.ui) || hover {
                cx.notify();
            }
            if let Some((_, at)) = &stage.input.down {
                let d = e.position - *at;
                if d.x.abs() > px(6.) || d.y.abs() > px(6.) {
                    stage.input.cancel_hold();
                }
            }
        }))
        .on_scroll(cx.listener(|stage, e: &ScrollEvent, _, cx| {
            let y = e.delta.pixel_delta(px(16.)).y;
            let kind = if y > px(0.) { PressKind::Up } else { PressKind::Down };
            if y != px(0.)
                && let Some(id) = stage.target(e.position, e.source == ScrollSource::Touch)
                && let Some(tile) = stage.tiles.get(id)
                && tile.read(cx).activate(kind, Some(e.position))
            {
                cx.stop_propagation();
            }
        }))
}
