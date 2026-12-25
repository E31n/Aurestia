//! Input, drawing and frame requests on the three seek tracks.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_ui_kit::controls::{SeekLook, SliderEvent, SliderState, seek_bar, slider_state, waveform_shape};
use gpui_kit::{
    Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _, Render, Styled as _, Subscription,
    TestAppContext, VisualTestContext, Window, WindowVisibility, div, point, px, size,
};

struct Bar {
    state: Entity<SliderState>,
    events: Vec<(f32, bool)>,
    _events: Subscription,
    width: f32,
    look: SeekLook,
    moving: bool,
    disabled: bool,
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(self.width)).child(
            seek_bar(&self.state, "Seek")
                .look(self.look.clone())
                .span(Some((0.1, 0.7)))
                .buffered([(0.0, 0.65), (0.8, 0.9)])
                .moving(self.moving)
                .disabled(self.disabled)
                .time(|share| format!("{:.0} seconds", share * 100.0).into()),
        )
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Bar>, &mut VisualTestContext) {
    cx.update(|cx| {
        au_ui_kit::init(cx);
        cx.set_reduce_motion(false);
    });
    let state = cx.update(|cx| slider_state(0.0, 100.0, 50.0, cx));
    let (bar, view) = cx.add_window_view(|_, cx| Bar {
        _events: cx.subscribe(&state, |bar: &mut Bar, _, event: &SliderEvent, _| {
            bar.events.push(match event {
                SliderEvent::Change(value) => (value.end(), false),
                SliderEvent::Release(value) => (value.end(), true),
            });
        }),
        state,
        events: Vec::new(),
        width: 400.0,
        look: SeekLook::Wave,
        moving: false,
        disabled: false,
    });
    view.simulate_resize(size(px(950.0), px(100.0)));
    view.run_until_parked();
    paint(view);
    (bar, view)
}

fn paint(view: &mut VisualTestContext) -> usize {
    view.update(|window, cx| {
        let requested = window.simulate_next_frame(cx);
        window.refresh();
        window.draw(cx).clear(cx);
        requested
    })
}

fn waveform() -> SeekLook {
    SeekLook::Waveform(Arc::from(vec![192; 400]))
}

#[gpui_kit::test]
fn the_keys_press_and_drag_all_move_the_slider(cx: &mut TestAppContext) {
    let (bar, view) = open(cx);
    let value = |view: &VisualTestContext| view.read(|cx| bar.read(cx).state.read(cx).value().end());
    let events = |view: &mut VisualTestContext| bar.update(view, |bar, _| std::mem::take(&mut bar.events));
    let at = |x| point(px(x), px(12.0));
    for look in [SeekLook::Wave, waveform(), SeekLook::Line] {
        bar.update(view, |bar, cx| {
            bar.look = look;
            cx.notify();
        });
        paint(view);
        view.update(|window, cx| window.focus_next(cx));
        paint(view);
        view.simulate_keystrokes("home right");
        assert_eq!(value(view), 1.0);
        assert_eq!(events(view), [(0.0, false), (0.0, true), (1.0, false), (1.0, true)]);

        view.simulate_mouse_down(at(100.0), MouseButton::Left, Modifiers::default());
        assert_eq!(value(view), 25.0);
        assert_eq!(events(view), [(25.0, false)]);
        for x in [140.0, 205.0, 300.0] {
            view.simulate_mouse_move(at(x), MouseButton::Left, Modifiers::default());
        }
        assert_eq!(value(view), 75.0);
        let changes = events(view);
        assert!(changes.len() >= 2 && changes.iter().all(|(_, released)| !released));
        view.simulate_mouse_up(at(300.0), MouseButton::Left, Modifiers::default());
        assert_eq!(events(view), [(75.0, true)]);
    }
}

#[gpui_kit::test]
fn disabled_bar_ignores_input(cx: &mut TestAppContext) {
    let (bar, view) = open(cx);
    bar.update(view, |bar, cx| {
        bar.disabled = true;
        bar.look = waveform();
        cx.notify();
    });
    paint(view);
    view.simulate_click(point(px(100.0), px(12.0)), Modifiers::default());
    view.update(|window, cx| window.focus_next(cx));
    paint(view);
    view.simulate_keystrokes("right");
    view.read(|cx| {
        assert!(bar.read(cx).events.is_empty());
        assert_eq!(bar.read(cx).state.read(cx).value().end(), 50.0);
    });
}

#[gpui_kit::test]
fn each_look_draws_at_every_width(cx: &mut TestAppContext) {
    let (bar, view) = open(cx);
    for width in [0.0, 40.0, 900.0] {
        for look in [
            SeekLook::Line,
            SeekLook::Wave,
            waveform(),
            SeekLook::Waveform(Arc::from([])),
            SeekLook::Waveform(Arc::from([0, 255, 64])),
        ] {
            bar.update(view, |bar, cx| {
                bar.width = width;
                bar.look = look;
                bar.moving = true;
                cx.notify();
            });
            paint(view);
            view.simulate_mouse_move(point(px(1.0), px(12.0)), None, Modifiers::default());
            paint(view);
            view.simulate_mouse_move(point(px(width - 1.0), px(12.0)), None, Modifiers::default());
            paint(view);
        }
    }
}

#[gpui_kit::test]
fn motion_stops_when_paused_hidden_or_reduced(cx: &mut TestAppContext) {
    let (bar, view) = open(cx);
    assert_eq!(paint(view), 0);
    bar.update(view, |bar, cx| {
        bar.moving = true;
        cx.notify();
    });
    paint(view);
    assert!(paint(view) > 0);
    view.simulate_visibility_change(WindowVisibility::Hidden);
    paint(view);
    assert_eq!(paint(view), 0);
    view.simulate_visibility_change(WindowVisibility::Visible);
    paint(view);
    assert!(paint(view) > 0);
    bar.update(view, |bar, cx| {
        bar.moving = false;
        cx.notify();
    });
    paint(view);
    view.executor().advance_clock(Duration::from_millis(300));
    paint(view);
    assert_eq!(paint(view), 0);

    bar.update(view, |bar, cx| {
        bar.look = waveform();
        cx.notify();
    });
    paint(view);
    assert!(paint(view) > 0);
    view.executor().advance_clock(Duration::from_millis(300));
    paint(view);
    assert_eq!(paint(view), 0);
    bar.update(view, |bar, cx| {
        bar.look = SeekLook::Wave;
        bar.moving = true;
        cx.set_reduce_motion(true);
        cx.notify();
    });
    paint(view);
    assert_eq!(paint(view), 0);
}

#[test]
fn a_loud_song_still_shows_its_parts() {
    // As in most new songs: the verse is only a little quieter than the chorus.
    let song: Vec<u8> = (0..400).map(|i| if i % 200 < 100 { 218 } else { 250 }).collect();
    let shape = waveform_shape(&song);
    assert!(shape[0] < 110 && shape[150] == 255);
    // Nothing to stretch, and nothing to divide by.
    assert_eq!(&*waveform_shape(&[]), &[] as &[u8]);
    assert!(waveform_shape(&[0; 400]).iter().all(|&s| s == 0));
    assert!(waveform_shape(&[200; 400]).iter().all(|&s| s == 255));
}
