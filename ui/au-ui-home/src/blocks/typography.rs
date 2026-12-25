use std::sync::{Arc, LazyLock};
use std::time::Duration;

use au_contracts::widget::{Block, Enter, TextAlign, TextRole, TextValue};
use au_ui_kit::motion::{Preset, spring};
use au_ui_kit::sung_line::is_rtl;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, FontFeatures, FontWeight, IntoElement as _, ParentElement as _,
    Styled as _, Window, div, text,
};

use super::live;
use super::render::Part;
use crate::material;

pub(super) fn units(role: TextRole) -> f32 {
    match role {
        TextRole::Display => 4.,
        TextRole::Title => 2.65,
        TextRole::Label | TextRole::Mono => 1.5,
        TextRole::Numeral => 4.4,
        _ => 1.65,
    }
}

#[derive(Default)]
pub(super) struct Roll {
    shown: Option<String>,
    old: String,
    turn: f32,
}

impl Part {
    pub fn words(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let node = &self.data.node;
        let Block::Text {
            role,
            value,
            align,
            color,
            scale,
            lines,
        } = &node.block
        else {
            return div().into_any_element();
        };
        let style = &self.data.style;
        let mut s = match value {
            TextValue::Fixed(s) => s.clone(),
            TextValue::Live(v) => live::text(*v, self.number(*v)),
            _ => String::new(),
        };
        if style.fonts.caps && *role == TextRole::Label {
            s = s.to_uppercase();
        }
        let font = if style.override_font {
            &style.look.font
        } else {
            match role {
                TextRole::Title | TextRole::Display => &style.fonts.display,
                TextRole::Numeral | TextRole::Mono => &style.fonts.numeral,
                _ => &style.fonts.body,
            }
        };
        let family = material::family(font, style.folder.as_deref(), cx);
        let em = style.px(units(*role) * scale * style.look.text_scale);
        let step = em * 1.25;
        let mut body = div()
            .w_full()
            .min_w_0()
            .font_family(family)
            .font_weight(FontWeight(f32::from(font.weight)))
            .text_color(style.color(color, window, cx))
            .text_size(em)
            .line_height(step);
        body = if *align == TextAlign::Center {
            body.text_center()
        } else if (*align == TextAlign::End) != is_rtl(&s) {
            body.text_right()
        } else {
            body.text_left()
        };
        body = match *lines {
            0 => body,
            1 => body.truncate(),
            n => body.line_clamp(usize::from(n)).text_ellipsis(),
        };
        if matches!(role, TextRole::Mono | TextRole::Numeral) {
            static TABULAR: LazyLock<FontFeatures> =
                LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_owned(), 1)])));
            body = body.font_features(TABULAR.clone());
        }
        if style.animate && node.common.enter == Enter::Type && matches!(value, TextValue::Fixed(_)) {
            let count = s.chars().count();
            let duration = Duration::from_millis((count as u64 * 28).clamp(80, 600));
            return body
                .with_animation("type", Animation::new(duration), move |body, t| {
                    let visible = s.chars().take((t * count as f32).ceil() as usize).collect::<String>();
                    body.child(text!(visible))
                })
                .into_any_element();
        }
        if *role == TextRole::Numeral && style.animate {
            let roll = &mut self.roll;
            if roll.shown.as_ref() != Some(&s)
                && let Some(old) = roll.shown.replace(s.clone())
            {
                roll.old = old;
                roll.turn += 1.;
            }
            let left = (roll.turn - spring("roll", roll.turn, Preset::Snappy, window, cx)).clamp(0., 1.);
            if left > 0.001 {
                return body
                    .relative()
                    .h(step)
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .w_full()
                            .top(step * (left - 1.))
                            .opacity(left)
                            .child(roll.old.clone()),
                    )
                    .child(
                        div()
                            .absolute()
                            .w_full()
                            .top(step * left)
                            .opacity(1. - left)
                            .child(text!(s)),
                    )
                    .into_any_element();
            }
        }
        body.child(text!(s)).into_any_element()
    }
}
