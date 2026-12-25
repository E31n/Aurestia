//! The stage owns placement. Living art can replace either picture independently.

mod placement;

pub use placement::{adjust_hero, adjust_scene, emblem_center, parallax, picture_point};
pub(crate) use placement::fit;

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtRef, ArtState};
use au_ui_kit::backdrop::veil;
use au_ui_kit::cover::cover;
use au_ui_kit::{Registry, Tokens, UiCx, picture};
use gpui_kit::{
    AnyElement, App, Bounds, Div, InteractiveElement as _, IntoElement, ObjectFit, ParentElement as _, Pixels,
    Styled as _, StyledImage as _, div,
};

use crate::StageArea;
use crate::area::at;

pub fn register(_: &mut Registry) {}

pub(crate) fn art(
    state: Option<&ArtState>,
    source: &ArtRef,
    bounds: Bounds<Pixels>,
    ui: &UiCx,
    id: &'static str,
    animate: bool,
) -> Option<AnyElement> {
    if let Some(ArtState::Ready { path, moving, .. }) = state {
        let image = picture(path.clone()).size_full().object_fit(ObjectFit::Cover);
        return Some(if *moving && animate {
            image.id(id).into_any_element()
        } else {
            image.into_any_element()
        });
    }
    if matches!(source, ArtRef::Cover) {
        let track = ui.engine.slices().playback.borrow();
        let id = track.track.as_ref().and_then(|track| track.cover);
        let side = bounds.size.width.max(bounds.size.height);
        return Some(
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .overflow_hidden()
                .child(div().flex_shrink_0().size(side).child(cover(id, side)))
                .into_any_element(),
        );
    }
    None
}

pub fn layer(home: &HomeSlice, area: &StageArea, ui: &UiCx, animate: bool, cx: &App) -> Div {
    let t = Tokens::get(cx);
    let scene = &home.doc.scene;
    let mut layer = div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .bg(t.background)
        .child(veil());
    if let Some(image) = art(Some(&home.scene), &scene.art, area.scene, ui, "scene", animate) {
        layer = layer.child(at(area.scene, area.bounds).child(image));
    }
    if scene.dim > 0. {
        layer = layer.child(div().absolute().inset_0().bg(t.scrim).opacity(scene.dim.clamp(0., 1.)));
    }
    if let (Some(hero), Some(bounds)) = (&home.doc.hero, area.character)
        && let Some(image) = art(Some(&home.hero), &hero.art, bounds, ui, "hero", animate)
    {
        layer = layer.child(at(bounds, area.bounds).child(image));
    }
    layer
}

pub(crate) fn hero_hit(bounds: Bounds<Pixels>, at: gpui_kit::Point<Pixels>, image: Option<&gpui_kit::RenderImage>) -> bool {
    let Some(p) = picture_point(bounds, at, false) else { return false };
    let Some(image) = image else { return true };
    let size = image.size(0);
    let (w, h) = (size.width.0 as usize, size.height.0 as usize);
    let x = ((p.x * w as f32) as usize).min(w.saturating_sub(1));
    let y = ((p.y * h as f32) as usize).min(h.saturating_sub(1));
    image.as_bytes(0).and_then(|data| data.get((y * w + x) * 4 + 3)).is_some_and(|a| *a > 8)
}
