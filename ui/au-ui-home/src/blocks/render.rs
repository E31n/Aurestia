use std::cell::Cell;
use std::rc::Rc;

use au_contracts::home::ArtState;
use au_contracts::widget::{Bind, Block, Enter, Live, Node};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::{Preset, spring};
use au_ui_kit::{UiCx, follow, follow_when, t};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AccessibleAction, AnyElement, App, Bounds, Context, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Pixels, Render, Role, Size, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window, canvas, div, radians, relative,
};

use super::bindings::Slider;
use super::layout::Child;
use super::pages::Pages;
use super::style::Appearance;
use super::typography::Roll;
use super::{chart, layout, live, media};

pub(super) struct Data {
    pub node: Rc<Node>,
    pub children: Vec<Child>,
    pub style: Rc<Appearance>,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
    pub sample: Rc<Cell<f32>>,
    pub page: Rc<Cell<usize>>,
}

pub(super) struct Part {
    pub data: Data,
    pub blend: super::blend::Blend,
    pub ui: UiCx,
    pub slider: Option<Slider>,
    pub pages: Pages,
    pub roll: Roll,
    /// The flex slot before any parent clips it, minus the block's own padding.
    pub room: Rc<Cell<Size<Pixels>>>,
    pub level: Rc<Cell<f32>>,
    pub beat: Rc<Cell<f32>>,
    pub tick: Option<(u64, Task<()>)>,
    lift: Option<Lift>,
}

struct Lift {
    hovered: bool,
    focus: FocusHandle,
    _focus_in: Subscription,
    _focus_out: Subscription,
}

impl Lift {
    fn new(window: &mut Window, cx: &mut Context<Part>) -> Self {
        let focus = cx.focus_handle();
        Self {
            hovered: false,
            _focus_in: cx.on_focus_in(&focus, window, |_, _, cx| cx.notify()),
            _focus_out: cx.on_focus_out(&focus, window, |_, _, _, cx| cx.notify()),
            focus,
        }
    }
}

/// Keep a slider drag or a running roll when the same control receives another frame.
/// Replacing its binding also replaces the subscriptions and any pending seek.
pub(super) fn compatible(before: &Block, after: &Block) -> bool {
    match (before, after) {
        (Block::Slider { of: a, .. }, Block::Slider { of: b, .. })
        | (Block::Toggle { of: a, .. }, Block::Toggle { of: b, .. }) => a == b,
        (Block::Carousel { every_s: a, .. }, Block::Carousel { every_s: b, .. }) => a == b,
        _ => {
            std::mem::discriminant(before) == std::mem::discriminant(after)
                && live::source(before) == live::source(after)
        }
    }
}

impl Part {
    pub fn new(ui: UiCx, data: Data, mounting: bool, cx: &mut Context<Self>) -> Self {
        let slices = ui.engine.slices();
        let block = &data.node.block;
        if matches!(block, Block::Slider { .. } | Block::Toggle { .. } | Block::Stars { .. }) {
            follow(&slices.widgets, cx, |_, _, _| {});
        }
        match block {
            Block::Toggle {
                of: Bind::Shuffle | Bind::Repeat,
                ..
            } => follow(&slices.queue, cx, |_, _, _| {}),
            Block::Toggle { of: Bind::Autoplay, .. } => follow(&slices.settings, cx, |_, _, _| {}),
            Block::Lyric { .. } => {
                follow(&slices.lyrics, cx, |_, _, _| {});
                follow(&slices.playback, cx, |_, _, _| {});
            }
            Block::Slider { of: Bind::Position, .. } => follow(&slices.playback, cx, |_, _, _| {}),
            Block::Toggle { of, .. } | Block::Slider { of, .. } => {
                let binding = of.clone();
                follow_when(
                    &slices.playback,
                    cx,
                    move |a, b| super::bindings::changed(&binding, a, b),
                    |_, _, _| {},
                );
            }
            _ if live::source(block) == Some(Live::Volume) => {
                follow_when(&slices.playback, cx, |a, b| a.dsp.volume != b.dsp.volume, |_, _, _| {});
            }
            _ if live::source(block) == Some(Live::Sleep) => {
                follow_when(&slices.playback, cx, |a, b| a.sleep != b.sleep, |_, _, _| {});
            }
            _ if matches!(live::source(block), Some(Live::Progress | Live::Left | Live::Position)) => {
                follow(&slices.playback, cx, |_, _, _| {});
            }
            _ => {}
        }
        let entering = if data.node.common.key.is_some() {
            !mounting
        } else {
            matches!(data.node.common.enter, Enter::Slide | Enter::Fade)
        };
        Self {
            blend: super::blend::Blend::new(entering && data.style.moves),
            ui,
            data,
            slider: None,
            pages: Pages::default(),
            roll: Roll::default(),
            room: Rc::default(),
            level: Rc::default(),
            beat: Rc::default(),
            tick: None,
            lift: None,
        }
    }

    fn content(&mut self, node: &Node, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let style = &self.data.style;
        let block = &node.block;
        let common = &node.common;
        match block {
            Block::Row { .. } | Block::Column { .. } | Block::Grid { .. } | Block::Stack { .. } => {
                layout::container(block, &self.data.children, style).into_any_element()
            }
            Block::Carousel { .. } | Block::Scroll { .. } => self.pages(window, cx),
            Block::Text { .. } => self.words(node, window, cx),
            Block::Cover { of, size } => {
                let mut art = cover(*of, style.px(*size)).turned(common.turn);
                if common.round > 0. {
                    art = art.round(style.px(common.round));
                }
                art.into_any_element()
            }
            Block::Picture { art, fit } => media::image(art, *fit, style, common.turn, style.px(common.round)),
            Block::Icon { name, size, color } => {
                let icon = media::icon(name, style.px(*size), style.color(color, window, cx));
                if common.turn == 0. {
                    icon.into_any_element()
                } else {
                    icon.rotate(radians(common.turn.to_radians())).into_any_element()
                }
            }
            Block::Emblem { size } => {
                let room = self.room.get();
                let mut side = style.px(*size);
                if room.width > gpui_kit::px(0.) && room.height > gpui_kit::px(0.) {
                    side = side.min(room.width).min(room.height);
                }
                media::emblem(style, side, window, cx)
            }
            Block::Bar { .. } | Block::Ring { .. } => self.gauge(window, cx),
            Block::Chart {
                values,
                style: kind,
                color,
            } => chart::chart(values, *kind, style.color(color, window, cx)),
            Block::Stars { value, track } => self.stars(*value, *track).into_any_element(),
            Block::Spectrum {
                style: kind,
                bars,
                color,
                look,
            } => media::visualizer(kind, look.clone(), *bars, style.color(color, window, cx), style),
            Block::Lyric {
                lines,
                translation,
                color,
            } => self
                .lyric(*lines, *translation, style.color(color, window, cx))
                .into_any_element(),
            Block::Button { icon, text, look } => {
                self.button(icon.as_deref(), text.as_deref(), *look).into_any_element()
            }
            Block::Slider { .. } => self.slider(window, cx).into_any_element(),
            Block::Toggle { of, icon, color } => self
                .toggle(of, icon.as_deref(), style.color(color, window, cx))
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moving = self.tick(window, cx);
        self.blend.sample(window, cx);
        let mut alpha = self.blend.shown;
        let node = self.data.node.clone();
        let mut content = self.content(&node, window, cx);
        if !self.blend.previous.is_empty() {
            let layer = |opacity| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(opacity)
            };
            let mut mix = div().relative().size_full();
            for i in 0..self.blend.previous.len() {
                let (old, weight) = self.blend.previous[i].clone();
                mix = mix.child(
                    layer(weight * (1. - alpha))
                        .id(("old-layer", i))
                        .child(self.content(&old, window, cx)),
                );
            }
            content = mix.child(layer(alpha).child(content)).into_any_element();
            alpha = 1.;
        }
        let data = &self.data;
        let c = &data.node.common;
        let style = &data.style;
        let block = &data.node.block;
        let bounds = data.bounds.clone();
        let measure = matches!(block, Block::Text { .. } | Block::Emblem { .. }).then(|| self.room.clone());
        let inset = style.px(2. * c.pad);
        let record = move |area: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            if let Some(room) = &measure {
                let inner = gpui_kit::size(area.size.width - inset, area.size.height - inset);
                if inner.width > gpui_kit::px(0.) && inner.height > gpui_kit::px(0.) && room.replace(inner) != inner {
                    window.request_animation_frame();
                }
            }
            let visible = area.intersect(&window.content_mask().bounds);
            bounds.set(visible);
            if moving && !visible.intersect(&window.visual_viewport_bounds()).is_empty() {
                au_ui_kit::motion::widget_frame(window, cx);
            }
        };
        let mut body = div()
            .id("block")
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(style.px(c.pad))
            .rounded(style.px(c.round))
            .opacity(c.opacity.clamp(0., 1.) * alpha);
        let turned = c.turn != 0.
            && matches!(
                block,
                Block::Cover { .. }
                    | Block::Icon { .. }
                    | Block::Picture {
                        art: ArtState::Ready { moving: false, .. },
                        ..
                    }
            );
        if !turned && !matches!(block, Block::Slider { .. }) {
            body = body.overflow_hidden();
        }
        let pulse = if style.tempo.playing && !matches!(block, Block::Text { .. }) {
            (c.pulse * style.tempo.pulse).clamp(0., 1.)
        } else {
            0.
        };
        if let Some(fill) = &c.fill {
            let mut ink = style.color(fill, window, cx);
            ink.l = (ink.l * (1. + 0.12 * pulse * self.beat.get())).min(1.);
            body = body.bg(ink);
        }
        if style.animate && (pulse > 0. || matches!(live::source(block), Some(Live::Beat | Live::Level))) {
            body = body.child(div().absolute().inset_0().child(self.meter()));
        }
        if pulse > 0. && c.fill.is_none() {
            let glow = style.tokens.accent.opacity(0.12 * pulse * self.beat.get());
            body = body.bg(glow);
        }
        if let Some(label) = c.label.as_ref().filter(|label| !label.is_empty())
            && matches!(
                block,
                Block::Column { .. } | Block::Row { .. } | Block::Stack { .. } | Block::Icon { .. }
            )
        {
            let label = label.clone();
            body = body.tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
        }
        if matches!(block, Block::Toggle { .. } | Block::Stars { .. } | Block::Slider { .. }) {
            // Stop the tile from starting a second gesture while a control owns this press.
            body = body.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        } else if c.press.is_some() || c.hold.is_some() {
            let label = super::label(&data.node)
                .map(|s| s.to_owned().into())
                .unwrap_or_else(|| t!("blocks.action"));
            if !matches!(block, Block::Button { .. }) {
                let weak = cx.weak_entity();
                body = body
                    .role(Role::Button)
                    .aria_label(label)
                    .tab_index(0)
                    .cursor_pointer()
                    .focus_visible(|s| s.border_2().border_color(style.tokens.focus))
                    .on_a11y_action(AccessibleAction::Click, move |_, _, cx| {
                        let _ = weak.update(cx, |part, _| part.press(false));
                    });
            }
            body = body
                .key_context("AuButton")
                .on_key_down(cx.listener(|part, event: &KeyDownEvent, window, cx| {
                    if !event.is_held
                        && !window.default_prevented()
                        && matches!(event.keystroke.key.as_str(), "enter" | "space" | " ")
                    {
                        part.press(event.keystroke.modifiers.shift);
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                }));
        }
        let settle = alpha < 1. && (c.key.is_some() || c.enter == Enter::Slide);
        if c.lift <= 0. {
            self.lift = None;
            if c.dx == 0. && c.dy == 0. && !settle {
                let marker = canvas(record, |_, (), _, _| {}).absolute().inset_0();
                return body.child(marker).child(content).into_any_element();
            }
        }
        // A cached Part lays out as a root. Position its child inside a stationary
        // slot and measure the whole drawing, including the keyboard focus border.
        let mut slot = div()
            .relative()
            .size_full()
            .on_children_prepainted(move |children, window, cx| {
                if let Some(&area) = children.last() {
                    record(area, window, cx);
                }
            });
        let dx = style.offset(if style.look.mirror { -c.dx } else { c.dx });
        let dy = style.offset(c.dy);
        let mut top = dy;
        if c.lift > 0. {
            let lift = self.lift.get_or_insert_with(|| Lift::new(window, cx));
            let control = matches!(
                block,
                Block::Button { .. } | Block::Slider { .. } | Block::Toggle { .. } | Block::Stars { .. }
            );
            let actionable = c.press.is_some() || c.hold.is_some();
            if actionable || control {
                body = body.track_focus(&lift.focus.clone().tab_stop(actionable && !control));
            }
            let raised = lift.hovered || lift.focus.contains_focused(window, cx);
            let target = if raised { c.lift } else { 0. };
            let height = if style.moves {
                spring("lift", target, Preset::Snappy, window, cx)
            } else {
                target
            };
            top -= style.offset(height);
            // Only the hover area stays put while the spring is moving.
            // The last child of the slot is always the drawing.
            slot = slot.child(
                div()
                    .id("lift-area")
                    .absolute()
                    .left(dx)
                    .w_full()
                    .top(dy - style.px(c.lift))
                    .bottom(-dy)
                    .on_hover(cx.listener(|part, hovered: &bool, _, cx| {
                        if let Some(lift) = &mut part.lift {
                            lift.hovered = *hovered;
                            cx.notify();
                        }
                    })),
            );
        }
        let body = body.child(content);
        if settle {
            let side = relative(0.96 + 0.04 * alpha);
            let drawing = div()
                .absolute()
                .left(dx)
                .top(top)
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(body.w(side).h(side));
            slot.child(drawing).into_any_element()
        } else {
            slot.child(body.absolute().left(dx).top(top)).into_any_element()
        }
    }
}
