//! What shows that a song is on its way: a line that runs from left to right and back, and a turning ring.

use std::f32::consts::TAU;
use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, ElementId, Hsla, InteractiveElement as _, IntoElement, LineCap,
    ParentElement, PathBuilder, PathStyle, Role, SharedString, StatefulInteractiveElement as _, StrokeOptions, Styled,
    TestSupportExt as _, canvas, div, linear, point, px, relative,
};

use crate::theme::Tokens;

/// The share of the line that is lit.
const LIT: f32 = 0.28;
/// There and back.
const TURN: Duration = Duration::from_millis(1_900);

/// Where the lit part begins, slower at both ends. `phase` 0 and 1 are the left end, 0.5 is the right one.
fn place(phase: f32) -> f32 {
    (1.0 - LIT) * (0.5 - 0.5 * (phase * TAU).cos())
}

/// Finite slow-stream download, with the same measured width as the seek rail.
pub fn download_line(id: &'static str, label: SharedString, percent: u8, height: f32, tokens: &Tokens) -> AnyElement {
    div()
        .id(id)
        .test_support()
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .w_full()
        .h(px(height))
        .rounded_full()
        .overflow_hidden()
        .bg(tokens.accent_fill().opacity(0.2))
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(relative(f32::from(percent.min(100)) / 100.))
                .bg(tokens.accent_fill()),
        )
        .into_any_element()
}

/// Takes the place of a seek bar as long as there is nothing to seek in.
pub fn loading_line(
    id: &'static str,
    label: SharedString,
    height: f32,
    radius: f32,
    tokens: &Tokens,
    still: bool,
) -> AnyElement {
    let accent = tokens.accent_fill();
    let lit = move |left: f32| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(relative(left))
            .w(relative(LIT))
            .rounded(px(radius))
            .bg(accent)
    };
    let track = div()
        .id(id)
        .test_support()
        .relative()
        .w_full()
        .h(px(height))
        .rounded(px(radius))
        .overflow_hidden()
        .bg(tokens.accent_fill().opacity(0.2))
        .role(Role::ProgressIndicator)
        .aria_label(label);
    if still {
        return track.child(lit(place(0.25))).into_any_element();
    }
    track
        .with_animation(
            ElementId::from(format!("{id}-line")),
            Animation::new(TURN).repeat().with_easing(linear),
            move |this, phase| this.child(lit(place(phase))),
        )
        .into_any_element()
}

/// A ring that turns, as large as its place.
pub fn loading_ring(id: &'static str, color: Hsla, still: bool) -> AnyElement {
    let place = div().absolute().inset_0();
    if still {
        return place.child(arc(0.0, color)).into_any_element();
    }
    place
        .with_animation(
            ElementId::from(format!("{id}-ring")),
            Animation::new(Duration::from_millis(900)).repeat().with_easing(linear),
            move |this, phase| this.child(arc(phase, color)),
        )
        .into_any_element()
}

/// Keep Pause interactive during a stall. Only opening a new track replaces the button.
pub fn buffering_button(id: &'static str, button: impl IntoElement, side: f32, color: Hsla, still: bool) -> AnyElement {
    div()
        .relative()
        .size(px(side))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(button)
        .child(loading_ring(id, color.opacity(0.85), still))
        .into_any_element()
}

/// Stands where the play button is until the song can be heard. It cannot be pressed.
pub fn loading_button(
    id: &'static str,
    label: SharedString,
    size: f32,
    radius: f32,
    tokens: &Tokens,
    still: bool,
) -> AnyElement {
    let ring = (size * 0.46).round();
    div()
        .id(id)
        .test_support()
        .size(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius))
        .bg(tokens.accent_fill().opacity(0.24))
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .child(
            div()
                .relative()
                .size(px(ring))
                .child(loading_ring(id, tokens.accent, still)),
        )
        .into_any_element()
}

fn arc(phase: f32, color: Hsla) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let size = bounds.size.width.min(bounds.size.height);
            let center = bounds.center();
            let radius = (size * 0.5 - px(2.0)).max(px(1.0));
            let at = |angle: f32| point(center.x + radius * angle.cos(), center.y + radius * angle.sin());
            let from = phase * TAU;
            let mut line = PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
                line_width: 2.5,
                line_cap: LineCap::Round,
                ..Default::default()
            }));
            line.move_to(at(from));
            line.arc_to(point(radius, radius), px(0.0), true, true, at(from + TAU * 0.68));
            if let Ok(path) = line.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size_full()
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_runs_there_and_back() {
        assert!(place(0.0).abs() < 1e-6);
        assert!(
            (place(0.5) - (1.0 - LIT)).abs() < 1e-6,
            "its right end touches the right end"
        );
        assert!((place(0.25) - place(0.75)).abs() < 1e-6, "the same way back");
        assert!(place(1.0).abs() < 1e-6, "and it starts again without a jump");
    }
}
