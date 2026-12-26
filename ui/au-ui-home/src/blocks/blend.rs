//! A new target takes the last painted mix as its starting point. The spring
//! lives on the cached view which paints it, so the stage never ticks for it.
use std::rc::Rc;

use au_contracts::widget::{Block, Enter, Node, TextValue};
use au_ui_kit::motion::{Preset, spring};
use gpui_kit::{App, ElementId, Window};

#[derive(Default)]
pub(super) struct Phase {
    generation: usize,
    prime: bool,
    running: bool,
}

impl Phase {
    pub fn start(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.prime = true;
        self.running = true;
    }

    pub fn sample(&mut self, name: &'static str, preset: Preset, window: &mut Window, cx: &mut App) -> f32 {
        if !self.running {
            return 1.;
        }
        let target = if std::mem::take(&mut self.prime) {
            // A new GPUI spring adopts its first target immediately.
            window.request_animation_frame();
            0_f32
        } else {
            1.
        };
        let channel = ElementId::from((name, self.generation));
        let t = spring(channel, target, preset, window, cx).clamp(0., 1.);
        self.running = t < 1.;
        t
    }
}

pub(super) struct Blend {
    phase: Phase,
    pub shown: f32,
    pub previous: Vec<(Rc<Node>, f32)>,
}

impl Blend {
    pub fn new(entering: bool) -> Self {
        let mut phase = Phase::default();
        if entering {
            phase.start();
        }
        Self {
            phase,
            shown: if entering { 0. } else { 1. },
            previous: Vec::new(),
        }
    }

    pub fn change(&mut self, before: &Rc<Node>, after: &Node, animate: bool) {
        if !animate {
            *self = Self::new(false);
            return;
        }
        let changed = match (&before.block, &after.block) {
            (
                Block::Text {
                    value: TextValue::Fixed(a),
                    ..
                },
                Block::Text {
                    value: TextValue::Fixed(b),
                    ..
                },
            ) => a != b && after.common.enter != Enter::Type,
            (Block::Cover { of: a, .. }, Block::Cover { of: b, .. }) => a != b,
            (Block::Picture { art: a, .. }, Block::Picture { art: b, .. }) => a != b,
            _ => false,
        };
        if !changed {
            return;
        }
        for (_, alpha) in &mut self.previous {
            *alpha *= 1. - self.shown;
        }
        self.previous.retain(|(_, alpha)| *alpha > 0.01);
        if self.shown > 0.01 {
            if self.previous.len() == 3 {
                self.previous.remove(0);
            }
            self.previous.push((before.clone(), self.shown));
        }
        self.shown = 0.;
        self.phase.start();
    }

    pub fn sample(&mut self, window: &mut Window, cx: &mut App) {
        self.shown = self.phase.sample("blend", Preset::Smooth, window, cx);
        if self.shown >= 1. {
            self.previous.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use au_contracts::ids::CoverId;

    fn record(id: i64) -> Rc<Node> {
        Rc::new(Node {
            block: Block::Cover {
                of: Some(CoverId(id)),
                size: 12.,
            },
            ..Node::default()
        })
    }

    #[test]
    fn interrupt_keeps_the_visible_weights_and_reduced_motion_discards_them() {
        let mut blend = Blend::new(false);
        blend.change(&record(1), &record(2), true);
        blend.shown = 0.25;
        blend.change(&record(2), &record(3), true);
        assert_eq!(blend.previous, [(record(1), 0.75), (record(2), 0.25)]);
        blend.change(&record(3), &record(4), false);
        assert!(blend.previous.is_empty());
        assert_eq!(blend.shown, 1.);
    }
}
