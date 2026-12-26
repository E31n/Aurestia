//! Handle movement is relative to the point grabbed, including beyond the bar.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_ui_kit::controls::{RangeHandle, range_marks};
use gpui_kit::base::LayoutDirection;
use gpui_kit::{
    Context, IntoElement, Modifiers, MouseButton, ParentElement as _, Render, Styled as _, TestAppContext,
    VisualTestContext, Window, div, point, px, size,
};

#[derive(Default)]
struct Bar {
    events: Vec<(RangeHandle, f64, bool)>,
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        div().relative().w(px(400.0)).h(px(44.0)).child(
            range_marks("marks", (0.25, 0.75), ["Start".into(), "End".into()], 0.125).on_move(
                move |handle, share, finished, cx| {
                    let _ = weak.update(cx, |bar, _| bar.events.push((handle, share, finished)));
                },
            ),
        )
    }
}

fn frame(view: &mut VisualTestContext) {
    view.run_until_parked();
    view.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
fn drag_stops_at_the_other_mark_and_mirrors_in_rtl(cx: &mut TestAppContext) {
    cx.update(au_ui_kit::init);
    let (bar, view) = cx.add_window_view(|_, _| Bar::default());
    view.simulate_resize(size(px(500.0), px(120.0)));
    for direction in [LayoutDirection::Ltr, LayoutDirection::Rtl] {
        view.update(|_, cx| direction.set_global(cx));
        frame(view);
        let at = |x| point(px(if direction.is_rtl() { 400.0 - x } else { x }), px(22.0));
        view.simulate_mouse_down(at(108.0), MouseButton::Left, Modifiers::default());
        view.simulate_mouse_move(at(208.0), MouseButton::Left, Modifiers::default());
        frame(view);
        view.simulate_mouse_up(at(380.0), MouseButton::Left, Modifiers::default());
        let events = bar.update(view, |bar, _| std::mem::take(&mut bar.events));
        assert!(events.contains(&(RangeHandle::Start, 0.5, false)));
        assert_eq!(events.last(), Some(&(RangeHandle::Start, 0.625, true)));
        assert_eq!(events.iter().filter(|event| event.2).count(), 1);
    }
}
