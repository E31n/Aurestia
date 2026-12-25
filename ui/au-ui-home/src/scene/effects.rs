//! Sparse, deterministic sprites. GPUI advances the transforms on its shared clock.

use std::time::Duration;

use au_contracts::home::{Effect, EffectKind, Idle};
use au_ui_kit::Tokens;
use gpui_kit::{
    Div, Easing, Hsla, ParentElement as _, Pixels, Size, Styled as _, TimedTransformation, Transformation, div, point,
    px, radians, size, svg,
};

#[derive(Clone, Copy)]
pub struct MotionState {
    playing: bool,
    idle: f32,
}

impl MotionState {
    pub fn new(visible: bool, reduced: bool, playing: bool, idle: f32) -> Self {
        Self {
            playing: visible && !reduced && playing,
            idle: idle.clamp(0., 4.),
        }
    }

    pub fn active(self, kind: EffectKind) -> bool {
        self.playing && (kind == EffectKind::Strings || self.idle > 0.)
    }

    pub(super) fn idle_active(self) -> bool {
        self.playing && self.idle > 0.
    }

    pub(super) fn hero(self, idle: Idle, height: Pixels, scale: f32, flip: bool) -> TimedTransformation {
        let x = if flip { -scale } else { scale };
        let rest = Transformation::scale(size(x, scale));
        let still = TimedTransformation::new(Duration::ZERO).from(rest);
        if !self.playing || self.idle == 0. {
            return still;
        }
        let half = height * 0.5;
        let (seconds, end) = match idle {
            Idle::Breathe => (
                5.,
                Transformation::scale(size(x * 1.006, scale * 1.006)).with_translation(point(px(0.), -half * 0.006)),
            ),
            Idle::Sway => {
                let angle = 0.017_f32;
                (
                    7.,
                    rest.with_rotation(radians(angle))
                        .with_translation(point(half * angle.sin(), half * (1. - angle.cos()))),
                )
            }
            _ => return still,
        };
        cycle(seconds / self.idle.max(0.05)).from(rest).to(end).alternate()
    }
}

fn cycle(seconds: f32) -> TimedTransformation {
    TimedTransformation::new(Duration::from_secs_f32(seconds))
        .with_easing(Easing::EaseInOut)
        .with_max_fps(30.)
}

fn density(kind: EffectKind) -> usize {
    match kind {
        EffectKind::Snow | EffectKind::Rain => 60,
        EffectKind::Petals | EffectKind::Shards => 16,
        EffectKind::Grain => 90,
        EffectKind::Scanlines => 1,
        EffectKind::Embers | EffectKind::Dust | EffectKind::Sparks => 36,
        _ => 0,
    }
}

/// Share the budget across kinds, even when a document repeats an effect.
pub fn sprite_counts(effects: &[Effect]) -> Vec<usize> {
    let mut counts = vec![0; effects.len()];
    let strings = effects.iter().any(|e| e.effect == EffectKind::Strings && e.amount > 0.);
    let mut remaining = if strings { 115 } else { 120 };
    for pass in 0..120 {
        let mut added = false;
        for (index, item) in effects.iter().enumerate() {
            if pass < (density(item.effect) as f32 * item.amount.clamp(0., 3.)).round() as usize {
                counts[index] += 1;
                remaining -= 1;
                if remaining == 0 {
                    return counts;
                }
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    counts
}

struct Sprite {
    shape: &'static str,
    color: Hsla,
    side: f32,
    travel: (f32, f32),
    turn: f32,
    seconds: f32,
}

fn sprite(kind: EffectKind, t: &Tokens, seed: f32) -> Sprite {
    let dot = r#"<circle cx="5" cy="5" r="4"/>"#;
    let light = if seed < 0.3 { t.accent } else { t.ink };
    let (shape, color, side, travel, turn, seconds) = match kind {
        EffectKind::Rain => (r#"<path d="M8 0 3 10 6 0Z"/>"#, t.ink, 23., (-16., 52.), 0., 1.1),
        EffectKind::Snow => (dot, t.ink, 5., (12., 54.), 0., 5.),
        EffectKind::Petals => (
            r#"<path d="M1 8Q0 1 9 1Q10 9 1 8"/>"#,
            t.accent,
            11.,
            (27., 38.),
            2.6,
            7.,
        ),
        EffectKind::Embers => (r#"<path d="M1 9 6 0 8 6 4 10Z"/>"#, t.accent, 6., (11., -53.), 0.8, 4.),
        EffectKind::Sparks => (
            r#"<path d="M5 0 6 4 10 5 6 6 5 10 4 6 0 5 4 4Z"/>"#,
            light,
            9.,
            (9., -15.),
            1.6,
            2.,
        ),
        EffectKind::Shards => (r#"<path d="M0 2 10 0 6 10Z"/>"#, light, 13., (-12., -23.), 1.25, 10.),
        EffectKind::Grain => (dot, t.ink, 2., (1., 1.), 0., 0.7),
        _ => (dot, light, 4., (17., -19.), 0., 8.),
    };
    Sprite {
        shape,
        color,
        side,
        travel,
        turn,
        seconds,
    }
}

pub(super) fn particles(effects: &[Effect], view: Size<Pixels>, motion: MotionState, t: &Tokens) -> Div {
    let mut base = div().absolute().inset_0().overflow_hidden();
    let mut seed = 0x9217a42_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    for (effect, count) in effects.iter().zip(sprite_counts(effects)) {
        let kind = effect.effect;
        for _ in 0..count {
            if kind == EffectKind::Scanlines {
                let (w, h) = (view.width.as_f32().max(1.), view.height.as_f32().max(1.) + 6.);
                let data = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}"><defs><pattern id="s" width="6" height="6" patternUnits="userSpaceOnUse"><rect width="6" height="1"/></pattern></defs><rect width="{w}" height="{h}" fill="url(#s)"/></svg>"#
                );
                let mut lines = svg()
                    .data(data.as_bytes())
                    .absolute()
                    .top(px(-6.))
                    .w(px(w))
                    .h(px(h))
                    .text_color(t.ink.opacity(0.06));
                if motion.active(kind) {
                    lines = lines.with_timed_transformation(
                        cycle(4. / motion.idle.max(0.05)).to(Transformation::translate(point(px(0.), px(6.)))),
                    );
                }
                base = base.child(lines);
                continue;
            }
            let depth = 0.45 + random() * 0.75;
            let s = sprite(kind, t, random());
            let side = px(s.side * depth);
            let data = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">{}</svg>"#,
                s.shape
            );
            let mut icon = svg()
                .data(data.as_bytes())
                .absolute()
                .size(side)
                .left(view.width * random())
                .top(view.height * random())
                .text_color(s.color.opacity(0.35 * depth));
            let duration = s.seconds * (0.7 + random());
            if motion.active(kind) {
                let offset = point(px(s.travel.0 * depth), px(s.travel.1 * depth));
                let end = Transformation::translate(offset)
                    .with_rotation(radians(s.turn))
                    .with_alpha(0.12);
                let mut timing = cycle(duration / motion.idle.max(0.05)).to(end);
                if matches!(
                    kind,
                    EffectKind::Rain | EffectKind::Snow | EffectKind::Embers | EffectKind::Petals
                ) {
                    timing = timing.with_translation_easing(Easing::Linear);
                } else {
                    timing = timing.alternate();
                }
                icon = icon.with_timed_transformation(timing);
            }
            base = base.child(icon);
        }
    }
    base
}
