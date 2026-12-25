//! The floating control pill and options menu for the visualiser page.

use au_ui_kit::controls::{DropdownMenu as _, IconSized as _, PopupMenu, PopupMenuItem, icon_button, icon_toggle};
use au_ui_kit::visualizer::Kind;
use au_ui_kit::{IconName, Tokens, t};
use gpui_kit::component::Side;
use gpui_kit::{
    Anchor, AnyElement, BoxShadow, Context, InteractiveElement as _, IntoElement as _, ParentElement as _, Styled as _,
    TestSupportExt as _, WeakEntity, div, hsla, point, px, text,
};

use super::Visualizer;
use super::prefs::{Density, Sensitivity};

impl Visualizer {
    pub(super) fn controls(&self, full: bool, cx: &Context<Self>) -> AnyElement {
        let tokens = Tokens::get(cx);
        let label = style_label(self.style);
        let (icon, action) = if full {
            (IconName::QuitFullScreen, t!("visualizer.leave"))
        } else {
            (IconName::FullScreen, t!("visualizer.enter"))
        };
        let previous = icon_button("visualizer-previous", IconName::AltArrowLeft, t!("visualizer.previous"))
            .sized(px(36.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.step(false, window, cx)));
        let next = icon_button("visualizer-next", IconName::AltArrowRight, t!("visualizer.next"))
            .sized(px(36.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.step(true, window, cx)));
        let info = div().id("visualizer-toggle-info").test_support().child(
            icon_toggle(
                "visualizer-info-btn",
                IconName::InfoCircle,
                t!("visualizer.info"),
                self.prefs.info,
            )
            .with_size(px(36.0))
            .icon_size(px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle_info(window, cx))),
        );
        let lyrics = div().id("visualizer-toggle-lyrics").test_support().child(
            icon_toggle(
                "visualizer-lyrics-btn",
                IconName::ChatSquareQuote,
                t!("visualizer.lyrics"),
                self.prefs.lyrics,
            )
            .with_size(px(36.0))
            .icon_size(px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle_lyrics(window, cx))),
        );
        let weak = cx.weak_entity();
        let sensitivity = self.prefs.sensitivity;
        let density = self.prefs.density;
        let options = div().id("visualizer-options-slot").test_support().child(
            icon_button("visualizer-options", IconName::Settings, t!("visualizer.options"))
                .sized(px(36.0), px(18.0))
                .text_color(tokens.ink_muted)
                .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                    populate_options_menu(menu, sensitivity, density, weak.clone())
                }),
        );
        let fullscreen = icon_button("visualizer-fullscreen", icon, action)
            .sized(px(36.0), px(18.0))
            .on_click(cx.listener(|view, _, window, cx| view.toggle(window, cx)));
        let divider = || div().mx(px(4.0)).h(px(16.0)).w(px(1.0)).bg(tokens.ink.opacity(0.12));
        div()
            .id("visualizer-controls")
            .test_support()
            .flex()
            .items_center()
            .gap(px(2.0))
            .px(px(7.0))
            .py(px(5.0))
            .bg(tokens.sheet_strong)
            .rounded(px(24.0))
            .shadow(pill_shadow(tokens))
            .child(previous)
            .child(
                div()
                    .id(label)
                    .test_support()
                    .w(px(116.0))
                    .text_center()
                    .text_size(px(14.0))
                    .child(text!(t!(label))),
            )
            .child(next)
            .child(divider())
            .child(info)
            .child(lyrics)
            .child(options)
            .child(divider())
            .child(fullscreen)
            .into_any_element()
    }
}

fn style_label(style: Kind) -> &'static str {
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
        Kind::TextWave => "visualizer.text-wave",
    }
}

fn populate_options_menu(
    mut menu: PopupMenu,
    sensitivity: Sensitivity,
    density: Density,
    weak: WeakEntity<Visualizer>,
) -> PopupMenu {
    menu = menu.check_side(Side::Right).label(t!("visualizer.sensitivity"));
    for option in Sensitivity::ALL {
        let weak = weak.clone();
        menu = menu.item(
            PopupMenuItem::new(t!(option.label_key()))
                .checked(sensitivity == option)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| view.set_sensitivity(option, cx));
                }),
        );
    }
    menu = menu.separator().label(t!("visualizer.bars-count"));
    for option in Density::ALL {
        let weak = weak.clone();
        menu = menu.item(
            PopupMenuItem::new(t!(option.label_key()))
                .checked(density == option)
                .on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |view, cx| view.set_density(option, cx));
                }),
        );
    }
    menu
}

fn pill_shadow(tokens: &Tokens) -> Vec<BoxShadow> {
    let alpha = if tokens.background.l < 0.5 { 0.30 } else { 0.14 };
    vec![BoxShadow {
        color: hsla(0.0, 0.0, 0.0, alpha),
        offset: point(px(0.0), px(8.0)),
        blur_radius: px(24.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}
