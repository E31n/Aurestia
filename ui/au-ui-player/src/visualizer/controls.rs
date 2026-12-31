//! The floating control pill and options menu for the visualiser page.

use au_ui_kit::controls::{ButtonVariants as _, IconSized as _, Sizable as _, icon_button, icon_toggle};
use au_ui_kit::visualizer::Kind;
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::button::Button;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::{
    AnyElement, BoxShadow, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _,
    TestSupportExt as _, div, hsla, point, px, text,
};

use super::{Mode, Visualizer};

impl Visualizer {
    pub(super) fn controls(&self, full: bool, compact: bool, height: f32, cx: &Context<Self>) -> AnyElement {
        let tokens = Tokens::get(cx);
        let label = style_label(self.style);
        use au_ui_kit::player_keys::{Action, BINDINGS};
        let settings = self.ui.engine.slices().settings.borrow();
        let saved = settings
            .values
            .get(&au_contracts::engine::SettingKey::Ui("shortcuts".into()));
        let hint = |action: Action, title: gpui_kit::SharedString| {
            let Some(binding) = BINDINGS.iter().find(|b| b.action == action) else {
                return title;
            };
            let key = saved
                .and_then(|map| map.get(binding.id))
                .and_then(|v| v.as_str())
                .unwrap_or(binding.keys[0]);
            if key.is_empty() {
                title
            } else {
                format!("{title} ({})", key.replace('-', "+").to_uppercase()).into()
            }
        };
        let choose_label = hint(Action::ChooseStyle, t!("visualizer.panel-choose"));
        let previous = hint(Action::PreviousStyle, t!("visualizer.panel-previous"));
        let next = hint(Action::NextStyle, t!("visualizer.panel-next"));
        let info = hint(Action::Information, t!("visualizer.panel-info"));
        let options = hint(Action::Options, t!("visualizer.panel-options"));
        let lyrics = if self.mode == Mode::Embedded && !full {
            t!("visualizer.panel-lyrics")
        } else {
            hint(Action::ToggleLyrics, t!("visualizer.panel-lyrics"))
        };
        let (icon, action) = if full {
            (IconName::QuitFullScreen, t!("visualizer.leave"))
        } else {
            (IconName::FullScreen, hint(Action::Fullscreen, t!("visualizer.enter")))
        };
        let previous = icon_button("visualizer-previous", IconName::AltArrowLeft, previous)
            .sized(px(36.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.step(false, window, cx)));
        let next = icon_button("visualizer-next", IconName::AltArrowRight, next)
            .sized(px(36.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.step(true, window, cx)));
        let info = div().id("visualizer-toggle-info").test_support().child(
            icon_toggle("visualizer-info-btn", IconName::InfoCircle, info, self.prefs.info)
                .with_size(px(36.0))
                .icon_size(px(18.0))
                .on_click(cx.listener(|view, _, window, cx| view.toggle_info(window, cx))),
        );
        let lyrics = div().id("visualizer-toggle-lyrics").test_support().child(
            icon_toggle(
                "visualizer-lyrics-btn",
                IconName::ChatSquareQuote,
                lyrics,
                self.prefs.lyrics,
            )
            .with_size(px(36.0))
            .icon_size(px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle_lyrics(window, cx))),
        );
        let options = div().id("visualizer-options-slot").test_support().child(
            icon_toggle(
                "visualizer-options",
                IconName::Settings,
                options,
                self.options.is_some(),
            )
            .with_size(px(36.0))
            .icon_size(px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle_options(window, cx))),
        );
        let fullscreen = icon_button("visualizer-fullscreen", icon, action)
            .sized(px(36.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle(window, cx)));
        let style_name = t!(label);
        let choose = Button::new("visualizer-select-style")
            .track_focus(&self.chooser_button)
            .ghost()
            .w_full()
            .h(px(36.0))
            .rounded(px(18.0))
            .accessibility_label(format!("{choose_label} · {style_name}"))
            .tooltip(choose_label)
            .aria_expanded(self.choosing)
            .on_click(cx.listener(|view, _, window, cx| view.toggle_chooser(window, cx)))
            .child(
                h_flex()
                    .w_full()
                    .justify_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id(label)
                            .test_support()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.0))
                            .child(text!(style_name)),
                    )
                    .child(
                        Icon::new(if self.choosing {
                            IconName::AltArrowUp
                        } else {
                            IconName::AltArrowDown
                        })
                        .with_size(px(14.0)),
                    ),
            );
        let styles = h_flex()
            .flex_1()
            .min_w_0()
            .children((!compact).then_some(previous))
            .child(
                div()
                    .id("visualizer-choose")
                    .test_support()
                    .flex_1()
                    .min_w_0()
                    .child(choose),
            )
            .children((!compact).then_some(next));
        let tools = h_flex()
            .flex_shrink_0()
            .gap(px(4.0))
            .child(info)
            .child(lyrics)
            .child(options)
            .child(fullscreen);
        div()
            .id("visualizer-controls")
            .w_full()
            .test_support()
            .flex()
            .flex_shrink_0()
            .h(px(height))
            .justify_center()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .bg(tokens.sheet_strong)
            .border_1()
            .border_color(tokens.sheet_edge)
            .rounded(px(24.0))
            .shadow(pill_shadow(tokens))
            .child(styles)
            .child(tools)
            .into_any_element()
    }
}

pub(super) fn style_label(style: Kind) -> &'static str {
    match style {
        Kind::Bars => "visualizer.bars",
        Kind::Mirror => "visualizer.mirror",
        Kind::Ring => "visualizer.ring",
        Kind::Burst => "visualizer.burst",
        Kind::Wave => "visualizer.wave",
        Kind::Strings => "visualizer.strings",
        Kind::Dots => "visualizer.dots",
        Kind::Ascii => "visualizer.ascii",
        Kind::Spectrogram => "visualizer.spectrogram",
        Kind::Line => "visualizer.line",
        Kind::Fill => "visualizer.fill",
        Kind::Spokes => "visualizer.spokes",
        Kind::Halo => "visualizer.halo",
        Kind::Ridges => "visualizer.ridges",
        Kind::Matrix => "visualizer.matrix",
        Kind::Led => "visualizer.led",
        Kind::AsciiLine => "visualizer.ascii-line",
        Kind::TextWave => "visualizer.text-wave",
    }
}

pub(super) fn pill_shadow(tokens: &Tokens) -> Vec<BoxShadow> {
    let alpha = if tokens.background.l < 0.5 { 0.30 } else { 0.14 };
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(8.0)),
        blur_radius: px(24.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}
