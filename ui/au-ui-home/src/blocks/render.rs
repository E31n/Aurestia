use std::cell::Cell;
use std::rc::Rc;

use au_contracts::widget::{Bind, Block, Enter, Live, Node};
use au_ui_kit::cover::cover;
use au_ui_kit::motion::Preset;
use au_ui_kit::{UiCx, follow, t};
use gpui_kit::{
    AccessibleAction, Animation, AnimationExt as _, AnyElement, Bounds, Context, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, Pixels, Render, Role, SpringConfig, StatefulInteractiveElement as _,
    Styled as _, Task, Window, canvas, div, sampled_easing,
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
    pub ui: UiCx,
    pub slider: Option<Slider>,
    pub pages: Pages,
    pub roll: Roll,
    pub level: Rc<Cell<f32>>,
    pub beat: Rc<Cell<f32>>,
    pub tick: Option<Task<()>>,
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
    pub fn new(ui: UiCx, data: Data, cx: &mut Context<Self>) -> Self {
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
            Block::Toggle { .. } | Block::Slider { .. } => follow(&slices.playback, cx, |_, _, _| {}),
            _ if matches!(
                live::source(block),
                Some(Live::Progress | Live::Volume | Live::Left | Live::Sleep | Live::Position)
            ) =>
            {
                follow(&slices.playback, cx, |_, _, _| {});
            }
            _ => {}
        }
        Self {
            ui,
            data,
            slider: None,
            pages: Pages::default(),
            roll: Roll::default(),
            level: Rc::default(),
            beat: Rc::default(),
            tick: None,
        }
    }

    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let style = &self.data.style;
        let block = &self.data.node.block;
        match block {
            Block::Row { .. } | Block::Column { .. } | Block::Grid { .. } | Block::Stack { .. } => {
                layout::container(block, &self.data.children, style).into_any_element()
            }
            Block::Carousel { .. } | Block::Scroll { .. } => self.pages(window, cx),
            Block::Text { .. } => self.words(window, cx),
            Block::Cover { of, size } => cover(*of, style.px(*size)).into_any_element(),
            Block::Picture { art, fit } => media::image(art, *fit, style),
            Block::Icon { name, size, color } => {
                media::icon(name, style.px(*size), style.color(color, window, cx)).into_any_element()
            }
            Block::Emblem { size } => media::emblem(style, style.px(*size), window, cx),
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
            } => media::visualizer(kind, *bars, style.color(color, window, cx), style),
            Block::Lyric {
                lines,
                translation,
                color,
            } => self.lyric(*lines, *translation, style.color(color, window, cx)).into_any_element(),
            Block::Button { icon, text, look } => {
                self.button(icon.as_deref(), text.as_deref(), *look).into_any_element()
            }
            Block::Slider { .. } => self.slider(window, cx).into_any_element(),
            Block::Toggle { of, icon, color } => {
                self.toggle(of, icon.as_deref(), style.color(color, window, cx)).into_any_element()
            }
            _ => div().into_any_element(),
        }
    }
}

impl Render for Part {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let moving = self.tick(window, cx);
        let content = self.content(window, cx);
        let data = &self.data;
        let c = &data.node.common;
        let style = &data.style;
        let block = &data.node.block;
        let bounds = data.bounds.clone();
        let marker = canvas(
            move |area, window, _| {
                let visible = area.intersect(&window.content_mask().bounds);
                bounds.set(visible);
                if moving && !visible.is_empty() {
                    window.request_animation_frame();
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0();
        let mut body = div()
            .id("block")
            .relative()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .p(style.px(c.pad))
            .rounded(style.px(c.round))
            .opacity(c.opacity.clamp(0., 1.))
            .child(marker);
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
            body = body.on_key_down(cx.listener(|part, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    part.press(event.keystroke.modifiers.shift);
                    cx.stop_propagation();
                    window.prevent_default();
                }
            }));
        }
        let body = body.child(content);
        let mode = c.enter;
        if !style.animate || !matches!(mode, Enter::Slide | Enter::Fade) {
            return body.into_any_element();
        }
        let (_, ease) = sampled_easing(SpringConfig::new(420., 34., 1.), 0.005);
        let animation = Animation::new(Preset::Snappy.settles_in()).with_easing(move |t| ease(t).clamp(0., 1.));
        let travel = style.px(1.5);
        let opacity = c.opacity;
        body.with_animation("enter", animation, move |body, t| {
            let body = body.opacity(opacity * t);
            if mode == Enter::Slide {
                body.top(travel * (1. - t))
            } else {
                body
            }
        })
        .into_any_element()
    }
}
