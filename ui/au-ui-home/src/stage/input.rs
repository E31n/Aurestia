//! Route pointer gestures against the same placements the editor sees. The editor gets first refusal.

use std::time::Duration;

use au_contracts::nav::RouteKind;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    Context, DispatchPhase, Div, DragMoveEvent, ExternalPaths, InteractiveElement as _, KeystrokeEvent, LongPressEvent,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    ScrollEvent, ScrollSource, Styled as _, Subscription, Task, TouchDragEvent, TouchPhase, Window, canvas, px,
};

use super::Stage;
use crate::Hit;
use crate::tile::PressKind;

#[derive(Default)]
pub(crate) struct Input {
    down: Option<(String, Point<Pixels>)>,
    hold: Option<Task<()>>,
    sky: Option<Point<Pixels>>,
    tap: Option<(String, Task<()>)>,
}

impl Input {
    fn cancel_hold(&mut self) {
        self.down = None;
        self.sky = None;
        self.hold = None;
    }
}

/// Text inputs own keystrokes rather than the lobby behind them.
fn targets_input(event: &KeystrokeEvent) -> bool {
    event.context_stack.iter().any(|context| context.contains("Input"))
}

/// Pasting into a text field is never about the lobby behind it.
fn pastes_text(event: &KeystrokeEvent) -> bool {
    let key = &event.keystroke;
    key.key == "v" && (key.modifiers.control || key.modifiers.platform) && targets_input(event)
}

pub(super) fn restore_key(window: &Window, cx: &mut Context<Stage>) -> Subscription {
    let handle = window.window_handle();
    let page = cx.weak_entity();
    cx.intercept_keystrokes(move |event, window, cx| {
        // The palette keeps Home mounted. Its dialog owns the keys, including Escape.
        if window.window_handle() != handle
            || window.default_prevented()
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
            || au_ui_kit::player_keys::in_popup(event, cx)
        {
            return;
        }
        let focused_input = targets_input(event) || window.has_focused_input(cx);
        let _ = page.update(cx, |stage, cx| {
            if stage.ui.nav.current(cx).kind != RouteKind::Home {
                return;
            }
            // Only the editor's own overlays (picker sheet and tile settings) route keys while an input is focused.
            if focused_input && !stage.editor.has_overlay() {
                return;
            }
            if stage.hidden {
                stage.set_hidden(false, cx);
            } else if event.input_preference == gpui_kit::InputPreference::CharacterInput
                || pastes_text(event)
                || !stage.editor_key(&event.keystroke, window, cx)
            {
                return;
            }
            window.prevent_default();
            cx.stop_propagation();
        });
    })
}

impl Stage {
    fn cancel_sky_on_move(&mut self, p: Point<Pixels>) {
        if let Some(start) = self.input.sky {
            let d = p - start;
            if d.x.abs() > px(3.) || d.y.abs() > px(3.) {
                self.input.cancel_hold();
            }
        }
    }

    fn sky_hold(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.input.sky = Some(at);
        self.input.hold = Some(cx.spawn(async move |page, cx| {
            cx.background_executor().timer(Duration::from_millis(600)).await;
            let _ = page.update(cx, |stage, cx| {
                stage.editor.cancel();
                stage.scene.cancel();
                crate::editor::settings(&stage.ui, cx);
            });
        }));
    }

    fn editor_press(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.hidden || self.editor.in_search(e.position) || self.in_setting_input(e.position) {
            return false;
        }
        // The editor offers a context menu only if the content has no hold action.
        let handled = !self.editor.loose
            && e.button == MouseButton::Right
            && self
                .area
                .as_ref()
                .is_some_and(|area| match area.hit(e.position, false) {
                    Some(Hit::Tile { id, .. }) => self
                        .tiles
                        .get(id)
                        .is_some_and(|body| body.read(cx).activate(PressKind::Hold, Some(e.position))),
                    Some(Hit::Scene | Hit::Character) => self.scene.down(area, e, &self.ui, window, cx),
                    None => false,
                });
        if handled {
            self.dismiss_menu(cx);
            cx.notify();
        } else if !self.editor_down(e, window, cx) {
            return false;
        }
        self.input.cancel_hold();
        self.input.tap = None;
        if self.editor.sky_press() {
            self.sky_hold(e.position, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
        true
    }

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
        if self.editor.loose || e.button != MouseButton::Left {
            return;
        }
        let Some(id) = self
            .target(e.position, window.last_input_was_touch())
            .map(str::to_owned)
        else {
            if let Some(area) = &self.area {
                if self.scene.down(area, e, &self.ui, window, cx) {
                    cx.notify();
                    cx.stop_propagation();
                }
                if !self.scene.awaiting_hold() && area.hit(e.position, false) == Some(Hit::Scene) {
                    self.sky_hold(e.position, cx);
                }
            }
            return;
        };
        let Some(body) = self.tiles.get(&id) else { return };
        body.read(cx).focus.clone().focus(window, cx);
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
        cx.stop_propagation();
    }

    fn up(&mut self, e: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.input.hold = None;
        self.input.sky = None;
        if self.editor.loose {
            return;
        }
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

fn touch_drag(stage: &mut Stage, e: &TouchDragEvent, window: &mut Window, cx: &mut Context<Stage>) {
    if !stage.editor.loose
        || !stage.editor.inside(e.start_position)
        || stage.editor.in_search(e.start_position)
        || stage.in_setting_input(e.start_position)
    {
        return;
    }
    match e.phase {
        TouchPhase::Started => {
            stage.editor_press(
                &MouseDownEvent {
                    position: e.start_position,
                    button: MouseButton::Left,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                },
                window,
                cx,
            );
        }
        TouchPhase::Moved => {
            stage.cancel_sky_on_move(e.position);
            stage.editor_motion(e.position, Modifiers::none(), cx);
        }
        TouchPhase::Ended => {
            stage.input.cancel_hold();
            stage.editor_up(
                &MouseUpEvent {
                    position: e.position,
                    button: MouseButton::Left,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                },
                cx,
            );
        }
        TouchPhase::Cancelled => {
            stage.input.cancel_hold();
            stage.editor.cancel();
            cx.notify();
        }
    }
    window.prevent_default();
    cx.stop_propagation();
}

fn gestures(cx: &Context<Stage>) -> impl gpui_kit::IntoElement + use<> {
    let page = cx.weak_entity();
    let touch = page.clone();
    canvas(
        |_, _, _| (),
        move |_, (), window, _| {
            window.on_mouse_event(move |e: &TouchDragEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = touch.update(cx, |stage, cx| touch_drag(stage, e, window, cx));
            });
            // Not on an element: those miss what is dropped when the last thing somebody used was a key.
            let drop = page.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _ = drop.update(cx, |stage, cx| {
                    let Some(files) = stage.editor.take_drop(cx) else {
                        return;
                    };
                    if stage.hidden {
                        stage.set_hidden(false, cx);
                    }
                    stage.take_files(&files, cx);
                    cx.stop_propagation();
                });
            });
            window.on_mouse_event(move |e: &LongPressEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.phase != TouchPhase::Started {
                    return;
                }
                let _ = page.update(cx, |stage, cx| {
                    if stage.editor.loose || !stage.editor.inside(e.start_position) {
                        return;
                    }
                    stage.input.cancel_hold();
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
                    } else if !stage.hidden && stage.target(e.start_position, true).is_none() {
                        crate::editor::settings(&stage.ui, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

pub(super) fn listen(root: Div, cx: &Context<Stage>) -> Div {
    root.child(gestures(cx))
        .on_mouse_down_out(cx.listener(|stage, _: &MouseDownEvent, window, cx| {
            stage.dismiss_menu(cx);
            stage.close_sheet(window, cx);
            stage.finish_settings(true, true, window, cx);
        }))
        .capture_any_mouse_down(cx.listener(|stage, e: &MouseDownEvent, window, cx| {
            stage.editor_press(e, window, cx);
        }))
        .on_drag_move(cx.listener(|stage, e: &DragMoveEvent<ExternalPaths>, _, cx| {
            let inside = e.bounds.contains(&e.event.position);
            let files = inside.then(|| e.drag(cx).paths().to_vec());
            stage.editor.hover_files(files);
            cx.notify();
        }))
        .capture_any_mouse_up(cx.listener(|stage, e: &MouseUpEvent, window, cx| {
            if !stage.editor.dragging() && (stage.editor.in_search(e.position) || stage.in_setting_input(e.position)) {
                return;
            }
            if e.button == MouseButton::Left && stage.editor.loose && !stage.editor.awaits_files(cx) {
                stage.input.cancel_hold();
                stage.editor_up(e, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .on_mouse_down(MouseButton::Left, cx.listener(Stage::down))
        .on_mouse_down(MouseButton::Right, cx.listener(Stage::down))
        .on_mouse_up(MouseButton::Left, cx.listener(Stage::up))
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|stage, e: &MouseUpEvent, _, cx| {
                stage.input.cancel_hold();
                stage.editor_up(e, cx);
                stage.scene.cancel();
            }),
        )
        .on_mouse_move(cx.listener(|stage, e: &MouseMoveEvent, _, cx| {
            if stage.editor.awaits_files(cx) {
                return;
            }
            stage.cancel_sky_on_move(e.position);
            if !stage.hidden {
                stage.editor_motion(e.position, e.modifiers, cx);
            }
            if stage.editor.loose {
                cx.stop_propagation();
                return;
            }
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
            if stage.editor.loose {
                stage.editor_scroll(e.position, y, e.modifiers.control, cx);
                cx.stop_propagation();
                return;
            }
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
