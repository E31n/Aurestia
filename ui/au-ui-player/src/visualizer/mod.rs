//! The visualiser fills the page, or covers the shell while the window is fullscreen.

use std::time::Duration;

use au_contracts::ids::CoverId;
use au_contracts::nav::RouteKind;
use au_ui_kit::backdrop::{self, veil};
use au_ui_kit::controls::{IconSized as _, icon_button};
use au_ui_kit::cover::cover;
use au_ui_kit::visualizer::{Kind, spectrum};
use au_ui_kit::{IconName, Registry, Tokens, UiCx, t};
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    AnyElement, AppContext as _, Context, InteractiveElement as _, IntoElement, KeyDownEvent, Keystroke,
    ParentElement as _, PlatformInput, Point, Render, Styled as _, Subscription, Task, TestSupportExt as _, Window,
    anchored, canvas, deferred, div, point, px, size, text,
};

const IDLE: Duration = Duration::from_secs(2);
const HIDE_POINTER: &str = "visualizer-hide-pointer";

pub fn register(reg: &mut Registry) {
    reg.view(RouteKind::Visualizer, |route, ui, window, cx| {
        let initial = route.text.as_deref().and_then(Kind::named).unwrap_or_default();
        cx.new(|cx| Visualizer::new(ui, initial, window, cx)).into()
    });
}

struct Visualizer {
    ui: UiCx,
    style: Kind,
    hidden: bool,
    timeout: Option<Task<()>>,
    _cover: Task<()>,
    _keys: Subscription,
    _visibility: Subscription,
}

impl Visualizer {
    fn new(ui: UiCx, style: Kind, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != handle {
                return;
            }
            let key = &event.keystroke;
            if key.key == HIDE_POINTER {
                window.prevent_default();
                cx.stop_propagation();
                return;
            }
            if key.modifiers.modified() || window.has_focused_input(cx) {
                return;
            }
            let handled = weak.update(cx, |view, cx| {
                if view.ui.nav.current(cx).kind != RouteKind::Visualizer {
                    return false;
                }
                match key.key.as_str() {
                    "left" => view.step(false, window, cx),
                    "right" => view.step(true, window, cx),
                    "f" => view.toggle(window, cx),
                    "escape" if window.is_fullscreen() => view.toggle(window, cx),
                    _ => return false,
                }
                true
            });
            if matches!(handled, Ok(true)) {
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        let visibility = cx.observe_window_visibility(window, |view, visibility, _, cx| {
            view.timeout = None;
            view.hidden = false;
            if visibility.is_visible() {
                cx.notify();
            }
        });
        // The canvas already handles play and pause. Position ticks should not redraw the page.
        let mut playback = ui.engine.slices().playback.clone();
        let mut previous = playback
            .borrow_and_update()
            .track
            .as_ref()
            .and_then(|track| track.cover);
        let covers = cx.spawn_in(window, async move |view, cx| {
            while playback.changed().await.is_ok() {
                let next = playback
                    .borrow_and_update()
                    .track
                    .as_ref()
                    .and_then(|track| track.cover);
                if next == previous {
                    continue;
                }
                previous = next;
                let _ = view.update_in(cx, |view, window, cx| {
                    if window.is_visible() && matches!(view.style, Kind::Ring | Kind::Burst) {
                        cx.notify();
                    }
                });
            }
        });
        Self {
            ui,
            style,
            hidden: false,
            timeout: None,
            _cover: covers,
            _keys: keys,
            _visibility: visibility,
        }
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let styles = Kind::ALL;
        let i = styles.iter().position(|&kind| kind == self.style).unwrap_or_default();
        let by = if forward { 1 } else { styles.len() - 1 };
        self.style = styles[(i + by) % styles.len()];
        self.reveal(window, cx);
        cx.notify();
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.timeout = None;
        self.hidden = false;
        window.toggle_fullscreen();
        cx.notify();
    }

    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_fullscreen() || !window.is_visible() {
            return;
        }
        if self.hidden {
            self.hidden = false;
            cx.notify();
        }
        // One cancellable deadline. A paused player does not have to keep rendering to check the clock.
        self.timeout = Some(cx.spawn_in(window, async move |view, cx| {
            cx.background_executor().timer(IDLE).await;
            let _ = cx.update(|window, cx| {
                if !window.is_fullscreen() || !window.is_visible() {
                    return;
                }
                let hide = view.update(cx, |view, cx| {
                    if view.ui.nav.current(cx).kind != RouteKind::Visualizer {
                        return false;
                    }
                    view.hidden = true;
                    cx.notify();
                    true
                });
                if matches!(hide, Ok(true))
                    && !window.has_focused_input(cx)
                    && cx.active_window().is_none_or(|active| active == window.window_handle())
                {
                    hide_pointer(window, cx);
                }
            });
        }));
    }

    fn controls(&self, full: bool, cx: &Context<Self>) -> AnyElement {
        let tokens = Tokens::get(cx);
        let label = match self.style {
            Kind::Bars => "visualizer.bars",
            Kind::Mirror => "visualizer.mirror",
            Kind::Ring => "visualizer.ring",
            Kind::Burst => "visualizer.burst",
            Kind::Wave => "visualizer.wave",
            Kind::Strings => "visualizer.strings",
            Kind::Dots => "visualizer.dots",
            Kind::Ascii => "visualizer.ascii",
            Kind::Spectrogram => "visualizer.spectrogram",
        };
        let (icon, action) = if full {
            (IconName::QuitFullScreen, t!("visualizer.leave"))
        } else {
            (IconName::FullScreen, t!("visualizer.enter"))
        };
        let previous = icon_button("visualizer-previous", IconName::AltArrowLeft, t!("visualizer.previous"))
            .sized(px(38.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.step(false, window, cx)));
        let next = icon_button("visualizer-next", IconName::AltArrowRight, t!("visualizer.next"))
            .sized(px(38.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.step(true, window, cx)));
        let fullscreen = icon_button("visualizer-fullscreen", icon, action)
            .sized(px(38.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle(window, cx)));
        div()
            .id("visualizer-controls")
            .test_support()
            .flex()
            .items_center()
            .p(px(5.0))
            .bg(tokens.sheet_strong)
            .border_1()
            .border_color(tokens.sheet_edge)
            .rounded(px(24.0))
            .child(previous)
            .child(
                div()
                    .id(label)
                    .test_support()
                    .w(px(112.0))
                    .text_center()
                    .text_size(px(14.0))
                    .child(text!(t!(label))),
            )
            .child(next)
            .child(div().mx(px(5.0)).h(px(18.0)).w(px(1.0)).bg(tokens.sheet_edge))
            .child(fullscreen)
            .into_any_element()
    }
}

impl Render for Visualizer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let full = window.is_fullscreen();
        if !full {
            self.timeout = None;
            self.hidden = false;
        } else if !self.hidden && self.timeout.is_none() {
            self.reveal(window, cx);
        }
        backdrop::sync(window, cx);
        let tokens = *Tokens::get(cx);
        let mut stage = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .occlude()
            .on_mouse_move(cx.listener(|view, _, window, cx| view.reveal(window, cx)))
            .on_any_mouse_down(cx.listener(|view, _, window, cx| view.reveal(window, cx)))
            .child(veil());

        let mut picture = div().relative().size_full().child(spectrum(self.style, 80, 1.0, None));
        if matches!(self.style, Kind::Ring | Kind::Burst) {
            let playback = self.ui.engine.slices().playback.borrow();
            picture = picture.child(center_art(playback.track.as_ref().and_then(|t| t.cover)));
        }
        stage = stage.child(
            div()
                .absolute()
                .inset_0()
                .px(px(20.0))
                .py(px(if full { 12.0 } else { 70.0 }))
                .child(picture),
        );
        if !self.hidden {
            stage = stage.child(
                div()
                    .absolute()
                    .bottom(px(16.0))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(self.controls(full, cx)),
            );
        }
        if full {
            let viewport = window.viewport_size();
            // Draw over the rail and player bar without changing the layout of the shell beneath.
            deferred(
                anchored()
                    .position(Point::default())
                    .child(stage.w(viewport.width).h(viewport.height)),
            )
            .into_any_element()
        } else {
            stage.into_any_element()
        }
    }
}

/// The page can be much narrower than the window. Fit the square's diagonal inside the actual ring.
fn center_art(id: Option<CoverId>) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let side = bounds.size.width.min(bounds.size.height) * 0.33;
            let center = bounds.center();
            let origin = point(center.x - side * 0.5, center.y - side * 0.5);
            let mut art = cover(id, side).into_any_element();
            let _ = art.prepaint_as_root(origin, size(side, side).into(), window, cx);
            art
        },
        |_, mut art, window, cx| art.paint(window, cx),
    )
    .absolute()
    .inset_0()
}

/// GPUI 0.3 keeps Platform::hide_cursor_until_mouse_moves private to the app. Its public
/// typing path calls that exact operation before key interception. Consume a private,
/// empty event there, without inserting text, running a binding or changing the app policy.
fn hide_pointer(window: &mut Window, cx: &mut gpui_kit::App) {
    window.dispatch_event(
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: Keystroke {
                key: HIDE_POINTER.into(),
                key_char: Some(String::new()),
                modifiers: Default::default(),
            },
            is_held: false,
            prefer_character_input: false,
        }),
        cx,
    );
}
