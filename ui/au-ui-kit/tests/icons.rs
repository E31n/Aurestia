//! The icons of the app: all there, all drawn, and the same one for the same thing.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::theme::ThemeMode;
use au_ui_kit::controls::{IconName, icon};
use au_ui_kit::testing::shot;
use au_ui_kit::{Assets, Tokens};
use gpui_kit::assets::IconNamed;
use gpui_kit::component::{Icon, Sizable, Size as IconSize};
use gpui_kit::{
    AppContext, AssetSource, Context, IntoElement, ParentElement, Render, Size, Styled, Window, div, px, size,
};

const GUIDE: &str = include_str!("../../README.md");

/// The icons in the table of `ui/README.md`, in its order.
fn guide() -> Vec<IconName> {
    let table = GUIDE
        .split("## Icons")
        .nth(1)
        .and_then(|rest| rest.split("## Tests").next())
        .unwrap();
    let cells = table
        .lines()
        .filter(|line| line.starts_with("| "))
        .skip(1)
        .flat_map(|line| line.split('|'));
    cells
        .flat_map(|cell| cell.split('`').skip(1).step_by(2))
        .map(|name| {
            let found = IconName::all().iter().find(|icon| format!("{icon:?}") == name);
            *found.unwrap_or_else(|| panic!("there is no `{name}`"))
        })
        .collect()
}

#[test]
fn names_and_pictures_belong_together() {
    assert!(IconName::all().len() > 1_600);
    for &icon in IconName::all() {
        assert_eq!(IconName::from_name(icon.name()), Some(icon));
        let svg = Assets.load(&icon.path()).unwrap().expect("a picture");
        let svg = str::from_utf8(&svg).unwrap();
        assert!(
            svg.ends_with("</svg>") && svg.contains("<path") || icon == IconName::Record,
            "{icon:?}: {svg}"
        );
        assert_eq!(svg.matches('<').count(), svg.matches('>').count(), "{icon:?}");
    }
    assert_eq!(IconName::MusicNote.name(), "music-note");
    assert_eq!(IconName::from_name("no-such-thing"), None);
}

#[test]
fn controls_of_the_library_look_the_same() {
    let ours = |name: &str| Assets.load(&IconName::from_name(name).unwrap().path()).unwrap();
    let library = |icon: gpui_kit::assets::IconName| Assets.load(&icon.path()).unwrap();
    assert_eq!(
        library(gpui_kit::assets::IconName::ChevronRight),
        ours("alt-arrow-right")
    );
    assert_eq!(library(gpui_kit::assets::IconName::CircleX), ours("close-circle"));
    assert_eq!(library(gpui_kit::assets::IconName::Search), ours("search"));
    assert!(
        library(gpui_kit::assets::IconName::WindowMinimize).is_some(),
        "the window keeps its own buttons"
    );
}

struct Sheet;

impl Render for Sheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        div()
            .size_full()
            .p_4()
            .flex()
            .flex_wrap()
            .content_start()
            .bg(tokens.background)
            .text_color(tokens.ink)
            .children(guide().into_iter().map(|name| {
                let at = |pixels: f32| Icon::new(name).with_size(IconSize::Size(px(pixels)));
                div()
                    .w(px(76.0))
                    .h(px(44.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(at(24.0))
                    .child(at(16.0))
            }))
            .child(
                icon("soundwave")
                    .with_size(IconSize::Size(px(40.0)))
                    .text_color(tokens.accent),
            )
    }
}

#[test]
fn icons_of_the_guide() {
    const WINDOW: Size<gpui_kit::Pixels> = size(px(800.0), px(320.0));
    for (name, mode) in [("icons-dark", ThemeMode::Dark), ("icons-light", ThemeMode::Light)] {
        shot(name, WINDOW, mode, |_, cx| cx.new(|_| Sheet).into());
    }
}
