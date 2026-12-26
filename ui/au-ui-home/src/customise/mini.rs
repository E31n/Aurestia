//! Miniature preview of a saved lobby, laid out with the real stage solver.

use std::sync::Arc;

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtRef, ArtState, LobbyPreview, Tile, Variant};
use au_contracts::ids::CoverId;
use au_ui_kit::backdrop::veil;
use au_ui_kit::cover::cover;
use au_ui_kit::{IconName, Tokens, small_picture};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, AvailableSpace, Bounds, IntoElement, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, black, canvas, div, px,
};

use crate::StageArea;
use crate::area::at;

/// Draws a 16:10 miniature of a lobby. While `preview` is `None`, only the ground shows.
pub(super) fn miniature(preview: Option<Arc<LobbyPreview>>, cover_id: Option<CoverId>, tokens: Tokens) -> AnyElement {
    let mut box_el = div()
        .relative()
        .w_full()
        .aspect_ratio(16.0 / 10.0)
        .rounded(px(12.0))
        .overflow_hidden()
        .border_1()
        .border_color(tokens.sheet_edge)
        .child(veil());
    if let Some(preview) = preview {
        box_el = box_el.child(
            canvas(
                move |bounds, window, cx| {
                    let mut element = draw_stage(&preview, cover_id, bounds, tokens);
                    element.prepaint_as_root(bounds.origin, bounds.size.map(AvailableSpace::Definite), window, cx);
                    element
                },
                |_, mut element, window, cx| element.paint(window, cx),
            )
            .absolute()
            .inset_0(),
        );
    }
    box_el.into_any_element()
}

fn draw_stage(preview: &LobbyPreview, cover_id: Option<CoverId>, bounds: Bounds<Pixels>, tokens: Tokens) -> AnyElement {
    let slice = HomeSlice {
        doc: Arc::new(preview.doc.clone()),
        scene: preview.scene.clone(),
        hero: preview.hero.clone(),
        ..HomeSlice::default()
    };
    let area = StageArea::new(&slice, bounds);
    let mut root = div().relative().size_full().overflow_hidden();

    // The cover of the song is behind everything already, blurred.
    if preview.doc.scene.art != ArtRef::Cover
        && let ArtState::Ready { path, .. } = &preview.scene
    {
        root = root.child(
            at(area.scene, area.bounds).child(small_picture(path.clone()).size_full().object_fit(ObjectFit::Cover)),
        );
    }
    let dim = preview.doc.scene.dim.clamp(0.0, 1.0);
    if dim > 0.0 {
        root = root.child(div().absolute().inset_0().rounded(px(11.0)).bg(black().opacity(dim)));
    }

    let hero_path = match &preview.hero {
        ArtState::Ready { path, .. } => Some(path.clone()),
        _ => None,
    };
    let mut hero_drawn = false;
    if area.hero_index == 0 {
        root = root.children(draw_hero(hero_path.as_deref(), area.character, area.bounds));
        hero_drawn = true;
    }

    let layout = match area.kind {
        au_contracts::home::LayoutKind::Portrait => &preview.doc.layouts.portrait,
        _ => &preview.doc.layouts.landscape,
    };
    for (index, placed) in area.tiles.iter().enumerate() {
        if !hero_drawn && index == area.hero_index {
            root = root.children(draw_hero(hero_path.as_deref(), area.character, area.bounds));
            hero_drawn = true;
        }
        if let Some(tile) = layout.tiles.iter().find(|tile| tile.id == placed.id) {
            root = root.child(draw_tile(placed.bounds, area.bounds, tile, cover_id, tokens));
        }
    }
    if !hero_drawn {
        root = root.children(draw_hero(hero_path.as_deref(), area.character, area.bounds));
    }
    root.into_any_element()
}

fn draw_hero(path: Option<&str>, bounds: Option<Bounds<Pixels>>, parent: Bounds<Pixels>) -> Option<AnyElement> {
    let path = path?;
    let bounds = bounds?;
    Some(
        at(bounds, parent)
            .child(
                small_picture(path.to_owned())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element(),
    )
}

fn draw_tile(
    bounds: Bounds<Pixels>,
    parent: Bounds<Pixels>,
    tile: &Tile,
    cover_id: Option<CoverId>,
    tokens: Tokens,
) -> AnyElement {
    let w = bounds.size.width.as_f32();
    let h = bounds.size.height.as_f32();
    let min_side = w.min(h);
    let radius = px((min_side * 0.25).clamp(2.0, 12.0));
    let widget = tile.widget.as_str();
    // What has no box in the lobby has none here.
    let boxed = !matches!(tile.style.variant, Variant::Bare | Variant::Gauge);
    let mut tile = at(bounds, parent)
        .rounded(radius)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center();
    if boxed {
        tile = tile.bg(tokens.sheet).border_1().border_color(tokens.sheet_edge);
    }

    if widget == "now-playing" {
        tile = tile.justify_start().child(cover(cover_id, px(min_side.max(6.0))));
    } else if min_side >= 18.0
        && let Some(name) = widget_icon(widget)
    {
        let icon_px = px((min_side * 0.44).clamp(10.0, 18.0));
        tile = tile.child(
            Icon::new(name)
                .with_size(gpui_kit::component::Size::Size(icon_px))
                .text_color(tokens.ink_subtle),
        );
    }
    tile.into_any_element()
}

fn widget_icon(widget: &str) -> Option<IconName> {
    match widget {
        "library" | "albums" | "artists" | "tracks" => Some(IconName::Library),
        "queues" | "queue" | "playlists" | "playlist" => Some(IconName::Playlist),
        "mixes" => Some(IconName::StarsMinimalistic),
        "radio" => Some(IconName::Radio),
        "stats" | "ring" => Some(IconName::Chart2),
        "bookmarks" => Some(IconName::Bookmark),
        "downloads" => Some(IconName::Download),
        "sources" => Some(IconName::Folder),
        "news" | "recent" | "clock" => Some(IconName::ClockCircle),
        "picture" => Some(IconName::Gallery),
        "settings" => Some(IconName::Settings),
        "lyrics" => Some(IconName::DocumentText),
        "sound" => Some(IconName::Soundwave),
        "search" => Some(IconName::Search),
        _ => None,
    }
}
