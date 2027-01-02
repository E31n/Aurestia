use au_contracts::home::{ArtState, Fit};
use au_contracts::widget::SpectrumLook;
use au_ui_kit::cover::turned_picture;
use au_ui_kit::visualizer::{DisplayFrame, Kind, Style as _, widget_spectrum};
use au_ui_kit::{IconName, colour, picture};
use gpui_kit::component::{Icon, Sizable as _, Size};
use gpui_kit::{
    AnyElement, App, Hsla, InteractiveElement as _, IntoElement as _, ObjectFit, ParentElement as _, Pixels,
    Styled as _, StyledImage as _, Window, canvas, div,
};

use super::style::Appearance;
use crate::decor;

pub(super) fn icon(name: &str, size: Pixels, ink: Hsla) -> Icon {
    Icon::new(IconName::from_name(name).unwrap_or(IconName::MusicNote))
        .with_size(Size::Size(size))
        .text_color(ink)
}

pub(super) fn emblem(skin: &Appearance, side: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
    let accent = colour(skin.look.accent);
    if let Some(image) = crate::scene::sign_picture(skin.sign_picture.as_ref(), skin.animate) {
        return div().size(side).child(image).into_any_element();
    }
    if skin.emblem.is_empty() {
        return icon("music-note", side, accent).into_any_element();
    }
    let layers = decor::layers(
        &skin.emblem,
        side.as_f32(),
        side.as_f32(),
        skin.tempo,
        accent,
        window,
        cx,
    );
    div().relative().size(side).child(layers).into_any_element()
}

pub(super) fn image(art: &ArtState, fit: Fit, skin: &Appearance, turn: f32, radius: Pixels) -> AnyElement {
    let base = div().size_full().overflow_hidden();
    let ArtState::Ready { path, moving, .. } = art else {
        return base
            .bg(skin.tokens.surface_raised)
            .flex()
            .items_center()
            .justify_center()
            .child(icon("music-note", skin.px(3.), colour(skin.look.ink_muted)))
            .into_any_element();
    };
    if !*moving && turn != 0. {
        return turned_picture(path.clone(), fit == Fit::Contain, radius, turn).into_any_element();
    }
    let fit = if fit == Fit::Contain {
        ObjectFit::Contain
    } else {
        ObjectFit::Cover
    };
    let image = picture(path.clone()).size_full().object_fit(fit);
    if *moving && skin.animate {
        base.child(image.id("picture")).into_any_element()
    } else {
        base.child(image).into_any_element()
    }
}

pub(super) fn visualizer(style: &str, look: SpectrumLook, bars: u8, ink: Hsla, skin: &Appearance) -> AnyElement {
    let kind = Kind::named(style).unwrap_or_default().with(look);
    let palette = [ink, skin.tokens.viz2, skin.tokens.viz3];
    if skin.animate {
        widget_spectrum(kind, bars, 1., Some(palette))
    } else {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                if !bounds.is_empty() {
                    kind.paint(&DisplayFrame::default(), bounds, bars, 1., palette, window);
                }
            },
        )
        .size_full()
        .into_any_element()
    }
}
