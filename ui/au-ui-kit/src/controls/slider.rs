use au_contracts::engine::{EngineApi, Intent, PlaybackIntent};
use gpui_kit::component::slider::Slider as Inner;
use gpui_kit::{
    App, AppContext, Entity, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, relative,
};

/// `Change` comes with every movement, `Release` once at the end. A key does both at once.
pub use gpui_kit::component::slider::{SliderEvent, SliderState};

use crate::theme::Tokens;

/// From `min` to `max`. A finger goes anywhere. The arrow keys move it by a hundredth, which is what the library does
/// when there are no steps.
pub fn slider_state(min: f32, max: f32, value: f32, cx: &mut App) -> Entity<SliderState> {
    cx.new(|_| SliderState::new().min(min).max(max).step(0.0).default_value(value))
}

/// A user's volume adjustment should be audible. Set the new level before restoring sound.
pub fn adjust_volume(engine: &dyn EngineApi, value: f32) {
    let muted = engine.slices().playback.borrow().dsp.muted;
    engine.dispatch(Intent::Playback(PlaybackIntent::SetVolume {
        value: value.clamp(0.0, 1.0),
    }));
    if muted {
        engine.dispatch(Intent::Playback(PlaybackIntent::SetMuted { on: false }));
    }
}

#[derive(IntoElement)]
pub struct Slider {
    state: Entity<SliderState>,
    label: SharedString,
    buffered: Vec<(f32, f32)>,
    disabled: bool,
    dimmed: bool,
    ink: Option<Hsla>,
}

/// `label` says what it changes, for a screen reader.
pub fn slider(state: &Entity<SliderState>, label: impl Into<SharedString>) -> Slider {
    Slider {
        state: state.clone(),
        label: label.into(),
        buffered: Vec::new(),
        disabled: false,
        dimmed: false,
        ink: None,
    }
}

impl Slider {
    /// Parts of the whole, from 0 to 1, that are loaded already. They are drawn under the bar.
    pub fn buffered(mut self, parts: impl IntoIterator<Item = (f32, f32)>) -> Self {
        self.buffered = parts.into_iter().collect();
        self
    }

    /// Another colour than the accent of the app, for a tile with a look of its own.
    pub fn ink(mut self, ink: Hsla) -> Self {
        self.ink = Some(ink);
        self
    }

    /// Keep a muted level visible and adjustable, including by keyboard.
    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let rtl = gpui_kit::base::LayoutDirection::global(cx).is_rtl();
        let loaded = Tokens::get(cx).ink_subtle.opacity(0.45);
        let parts = self
            .buffered
            .into_iter()
            .filter(|(from, to)| from < to)
            .map(move |(from, to)| {
                let (from, to) = (from.clamp(0.0, 1.0), to.clamp(0.0, 1.0));
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(if rtl { 1.0 - to } else { from }))
                    .w(relative(to - from))
                    .rounded_full()
                    .bg(loaded)
            });
        // As high as the bar of the library, and centred the same way.
        let under = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .child(div().relative().w_full().h_1p5().children(parts));
        div()
            .id(("au-slider", self.state.entity_id()))
            .relative()
            .w_full()
            .opacity(if self.disabled {
                0.45
            } else if self.dimmed {
                0.6
            } else {
                1.0
            })
            .child(under)
            .child({
                let bar = Inner::new(&self.state)
                    .accessibility_label(self.label)
                    .disabled(self.disabled);
                match self.ink {
                    Some(ink) => bar.bg(ink).text_color(ink),
                    None => bar,
                }
            })
    }
}
