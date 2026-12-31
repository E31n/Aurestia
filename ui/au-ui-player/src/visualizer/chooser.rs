//! Direct selection and compact live previews, using the stage's shared analysis.

use au_ui_kit::controls::{ButtonVariants as _, icon_button};
use au_ui_kit::visualizer::{Kind, preview};
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{
    AnyElement, Context, FontWeight, InteractiveElement as _, IntoElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, px, text,
};

use super::Visualizer;
use super::controls::{pill_shadow, style_label};

const GROUPS: &[(&str, &[Kind])] = &[
    (
        "visualizer.artwork",
        &[Kind::Ring, Kind::Spokes, Kind::Halo, Kind::Burst],
    ),
    (
        "visualizer.meters",
        &[
            Kind::Bars,
            Kind::Mirror,
            Kind::Matrix,
            Kind::Led,
            Kind::Dots,
            Kind::Spectrogram,
        ],
    ),
    (
        "visualizer.traces",
        &[Kind::Line, Kind::Fill, Kind::Wave, Kind::Ridges, Kind::Strings],
    ),
    ("visualizer.characters", &[Kind::Ascii, Kind::AsciiLine, Kind::TextWave]),
];

impl Visualizer {
    pub(super) fn toggle_chooser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.options = None;
        self.choosing = !self.choosing;
        if self.choosing {
            window.focus(&self.selected_choice, cx);
            // Opening with S or a click does not trigger GPUI's Tab focus reveal.
            // Each section contributes a heading followed by two-column rows.
            let mut row = 0;
            for &(_, styles) in GROUPS {
                row += 1;
                if let Some(index) = styles.iter().position(|&kind| kind == self.style) {
                    self.choices_scroll.scroll_to_item(row + index / 2);
                    break;
                }
                row += styles.len().div_ceil(2);
            }
        } else {
            window.focus(&self.chooser_button, cx);
        }
        self.reveal(window, cx);
        cx.notify();
    }

    fn choice(&self, style: Kind, playing: bool, cx: &Context<Self>) -> AnyElement {
        let tokens = Tokens::get(cx);
        let selected = self.style == style;
        let label = t!(style_label(style));
        let setup = self.prefs.setup(style);
        let drawing = style
            .with(setup.look)
            .album(au_ui_kit::backdrop::visualizer_colors(self.prefs.color_style, cx))
            .gradient(self.gradient);
        let content = h_flex()
            .w_full()
            .gap(px(8.0))
            .child(div().w(px(38.0)).h(px(28.0)).flex_shrink_0().child(preview(
                drawing,
                f32::from(setup.gain) / 100.0,
                playing,
            )))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .child(text!(label.clone())),
            );
        let choice = Button::new(style.name())
            .ghost()
            .accessibility_label(label)
            .w_full()
            .h(px(46.0))
            .px(px(8.0))
            .rounded(px(12.0))
            .toggled(selected)
            .aria_selected(selected)
            .border_1()
            .border_color(if selected { tokens.accent } else { tokens.border })
            .bg(if selected {
                tokens.accent_soft
            } else {
                tokens.surface_raised
            })
            .text_color(if selected { tokens.accent_soft_ink } else { tokens.ink })
            .child(content)
            .on_click(cx.listener(move |view, _, window, cx| view.choose(style, window, cx)));
        let choice = if selected {
            choice.track_focus(&self.selected_choice)
        } else {
            choice
        };
        div().flex_1().min_w_0().child(choice).into_any_element()
    }

    pub(super) fn chooser(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.choosing {
            return None;
        }
        let playing = self.ui.engine.slices().playback.borrow().status == au_contracts::engine::PlayStatus::Playing;
        let tokens = Tokens::get(cx);
        let mut list = v_flex()
            .id("visualizer-choices")
            .test_support()
            .w_full()
            .min_h_0()
            .gap(px(6.0))
            .overflow_y_scroll()
            .track_scroll(&self.choices_scroll);
        for &(heading, styles) in GROUPS {
            list = list.child(
                div()
                    .flex_shrink_0()
                    .pt(px(8.0))
                    .px(px(4.0))
                    .text_size(px(12.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tokens.ink_muted)
                    .child(text!(t!(heading))),
            );
            for pair in styles.chunks(2) {
                let mut row = h_flex().w_full().flex_shrink_0().gap(px(6.0));
                for &style in pair {
                    row = row.child(self.choice(style, playing, cx));
                }
                if pair.len() == 1 {
                    row = row.child(div().flex_1());
                }
                list = list.child(row);
            }
        }
        let header = h_flex()
            .w_full()
            .flex_shrink_0()
            .pl(px(4.0))
            .justify_between()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(t!("visualizer.styles"))),
            )
            .child(
                icon_button(
                    "visualizer-close-styles",
                    IconName::CloseCircle,
                    t!("visualizer.close-styles"),
                )
                .on_click(cx.listener(|view, _, window, cx| view.toggle_chooser(window, cx))),
            );
        Some(
            v_flex()
                .id("visualizer-chooser")
                .test_support()
                .w_full()
                .min_h_0()
                .p(px(12.0))
                .rounded(px(20.0))
                .bg(tokens.sheet_strong)
                .border_1()
                .border_color(tokens.sheet_edge)
                .shadow(pill_shadow(tokens))
                .occlude()
                .child(header)
                .child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_h_0()
                        .child(list)
                        .vertical_scrollbar(&self.choices_scroll),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_has_one_place_in_the_chooser() {
        for kind in Kind::ALL {
            let count = GROUPS
                .iter()
                .flat_map(|(_, styles)| styles.iter())
                .filter(|&&style| style == kind)
                .count();
            assert_eq!(count, 1, "{kind:?}");
        }
    }
}
