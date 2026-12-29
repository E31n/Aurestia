//! Keyboard navigation shared by the Now Playing and trim tests.

use gpui_kit::{Modifiers, VisualTestContext, point, px};

use super::{frame, more};

pub fn choose_more(view: &mut VisualTestContext, label: &str) {
    // Menu positions count selectable rows, skipping separators and accounting for optional actions.
    let menu = more(view);
    let position = menu
        .iter()
        .find(|item| item["role"] == "MenuItem" && item["label"] == label)
        .and_then(|item| item["position_in_set"].as_u64())
        .unwrap_or_else(|| panic!("missing menu position for {label}: {menu:#?}"));
    // A tall popup can open under the pointer and start with a hovered row.
    view.simulate_mouse_move(point(px(0.), px(0.)), None, Modifiers::none());
    frame(view);
    for _ in 0..position {
        view.simulate_keystrokes("down");
    }
    frame(view);
    view.simulate_keystrokes("enter");
    frame(view);
    frame(view);
}
