//! Short gestures move the painted rectangle, so the same transform also moves the hit
//! target. Notes use the compositor's timed SVG sprites. A reply never takes focus.

use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::time::Duration;

use au_contracts::home::{Gesture, Reaction, TileStyle, Variant};
use au_theme::skin::ResolvedSkin;
use au_ui_kit::{Tokens, colour, t};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::{
    AccessibleAction, App, Bounds, Div, FontWeight, InteractiveElement as _, KeyDownEvent, ParentElement as _, Pixels,
    Point, Role, StatefulInteractiveElement as _, Styled as _, Task, TimedTransformation, Transformation, Window, div,
    point, px, radians, size, svg,
};

use super::State;
use crate::StageArea;
use crate::area::at;
use crate::material;

type At = Point<Pixels>;

struct Movement {
    kind: Gesture,
    start: u64,
    spot: Option<At>,
}

struct Speech {
    hero: bool,
    text: String,
    spot: Option<At>,
    start: u64,
    wake: Option<Task<()>>,
}

#[derive(Default)]
pub(super) struct Feedback {
    sky: Option<Movement>,
    muse: Option<Movement>,
    speech: Option<Speech>,
}

impl Feedback {
    pub fn start(&mut self, hero: bool, reaction: &Reaction, spot: Option<At>, start: u64) {
        if let Some(kind) = reaction.gesture {
            let slot = if hero { &mut self.muse } else { &mut self.sky };
            *slot = Some(Movement { kind, start, spot });
        }
        if let Some(text) = reaction.say.as_ref().filter(|s| !s.trim().is_empty()) {
            self.speech = Some(Speech {
                hero,
                text: text.clone(),
                spot,
                start,
                wake: None,
            });
        }
    }

    pub fn pose(&mut self, area: &mut StageArea, now: u64, reduced: bool, window: &Window) -> Div {
        let mut notes = div().absolute().inset_0();
        for (slot, bounds) in [
            (&mut self.sky, Some(&mut area.scene)),
            (&mut self.muse, area.character.as_mut()),
        ] {
            let (Some(movement), Some(rect)) = (slot.as_ref(), bounds) else {
                continue;
            };
            let t = now.saturating_sub(movement.start) as f32 / 480.;
            if reduced || t >= 1. {
                *slot = None;
                continue;
            }
            window.request_animation_frame();
            let height = rect.size.height.min(area.bounds.size.height);
            let wave = (PI * t).sin();
            match movement.kind {
                Gesture::Hop => rect.origin.y -= height * (0.064 * wave),
                Gesture::Shake => rect.origin.x += height * (0.022 * (TAU * 3. * t).sin() * (1. - t)),
                Gesture::Nod => {
                    let dip = height * (0.045 * wave * wave);
                    rect.origin.y += dip;
                    rect.size.height -= dip;
                }
                Gesture::Notes => {
                    let origin = movement.spot.unwrap_or_else(|| rect.center()) - area.bounds.origin;
                    notes = notes.child(burst(origin, t));
                }
                _ => {}
            }
        }
        notes
    }
}

fn burst(origin: At, t: f32) -> Div {
    let data = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M9 5L22 2V17a4 3 0 1 1-2-2.6V7L11 9V19a4 3 0 1 1-2-2.6Z"/></svg>"#;
    let mut group = div().absolute().inset_0().opacity(((1. - t) * 1.4).min(1.));
    for i in [-1_f32, 0., 1.] {
        let spin = Transformation::rotate(radians(-0.24));
        let swing = TimedTransformation::new(Duration::from_millis(420))
            .from(spin)
            .to(Transformation::rotate(radians(0.24)))
            .alternate();
        group = group.child(
            svg()
                .data(data)
                .absolute()
                .size(px(20.))
                .left(origin.x + px(i * (14. + 36. * t) - 10.))
                .top(origin.y - px(12. + (96. - 26. * i.abs()) * t))
                .with_timed_transformation(swing),
        );
    }
    group
}

impl State {
    pub(crate) fn skin(&mut self, skin: Rc<ResolvedSkin>, folder: Option<String>) {
        self.bubble = Some((skin, folder));
    }

    pub(crate) fn button(
        &mut self,
        area: &StageArea,
        label: &str,
        activate: impl Fn(bool, &mut App) + Clone + 'static,
        cx: &mut App,
    ) -> Option<Div> {
        let bounds = area.character?;
        let focus = self.living.focus.get_or_insert_with(|| cx.focus_handle());
        let click = activate.clone();
        let ring = Tokens::get(cx).focus;
        let label = if label.is_empty() {
            t!("stage.title")
        } else {
            label.to_owned().into()
        };
        let control = div()
            .size_full()
            .id("lobby-character")
            .track_focus(&focus.clone().tab_index(area.tiles.len() as isize).tab_stop(true))
            .role(Role::Button)
            .aria_label(label)
            .on_a11y_action(AccessibleAction::Click, move |_, _, cx| click(false, cx))
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "enter" {
                    activate(e.keystroke.modifiers.shift, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
            .focus_visible(move |s| s.border_2().border_color(ring));
        Some(at(bounds, area.bounds).child(control))
    }

    pub(super) fn bubble(
        &mut self,
        area: &StageArea,
        now: u64,
        reduced: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Div> {
        let speech = self.living.feedback.speech.as_mut()?;
        let elapsed = now.saturating_sub(speech.start);
        if elapsed >= 3000 {
            self.living.feedback.speech = None;
            return None;
        }
        let fade = if reduced { 120 } else { 240 };
        if elapsed >= 3000 - fade {
            window.request_animation_frame();
        } else if speech.wake.as_ref().is_none_or(Task::is_ready) {
            let delay = Duration::from_millis(3000 - fade - elapsed);
            speech.wake = Some(cx.spawn(async move |cx| {
                cx.background_executor().timer(delay).await;
                cx.refresh();
            }));
        }
        let (skin, folder) = self.bubble.as_ref()?;
        let look = skin.tile(&TileStyle {
            variant: Variant::Bubble,
            ..Default::default()
        });
        let view = area.bounds;
        let anchor = speech.spot.unwrap_or_else(|| {
            let target = area.character.filter(|_| speech.hero).unwrap_or(view);
            point(target.center().x, target.origin.y + target.size.height * 0.32)
        });
        let font = (16. * look.text_scale).clamp(12., 24.);
        let width = px((speech.text.chars().count() as f32 * font * 0.64 + 36.).clamp(96., 360.))
            .min((view.size.width - px(16.)).max(px(1.)));
        let height = px(font * 1.5 + 20.);
        let x = anchor.x + px(18.);
        let y = anchor.y - height - px(12.);
        let left = view.origin.x + px(8.);
        let top = view.origin.y + px(8.);
        let bounds = Bounds {
            origin: point(
                x.clamp(left, (view.right() - width - px(8.)).max(left)),
                y.clamp(top, (view.bottom() - height - px(8.)).max(top)),
            ),
            size: size(width, height),
        };
        let alpha = ((3000 - elapsed) as f32 / fade as f32).min(1.);
        let family = material::family(&look.font, folder.as_deref(), cx);
        Some(
            at(bounds, view)
                .opacity(alpha * look.opacity)
                .child(material::surface(
                    &look,
                    bounds,
                    area.content_unit(),
                    folder.as_deref(),
                    window,
                    cx,
                ))
                .child(
                    LiveRegion::new("lobby-speech", speech.text.clone())
                        .absolute()
                        .inset_0()
                        .px(px(12.))
                        .truncate()
                        .text_center()
                        .font_family(family)
                        .font_weight(FontWeight(f32::from(look.font.weight)))
                        .text_size(px(font))
                        .line_height(height)
                        .text_color(colour(look.ink)),
                ),
        )
    }
}
