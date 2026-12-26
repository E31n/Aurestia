//! Still previews reuse the stage solver, tile materials and signs without mounting live widgets.
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtRef, ArtState, Tile};
use au_contracts::ids::{CoverId, PresetId};
use au_theme::skin::ResolvedSkin;
use au_ui_kit::backdrop::veil;
use au_ui_kit::cover::cover;
use au_ui_kit::{IconName, Tokens, UiCx, colour, small_picture, t};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, Context, IntoElement, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, Window, black, canvas, div, px, text,
};

use super::Lobbies;
use crate::area::at;
use crate::{StageArea, Tempo, decor, editor, material, stage};

pub(super) struct Mini {
    pub(super) home: Arc<HomeSlice>,
    skin: ResolvedSkin,
}

pub(super) fn miniature(
    id: PresetId,
    preview: Option<Rc<Mini>>,
    cover: Option<CoverId>,
    failed: bool,
    cx: &Context<Lobbies>,
) -> AnyElement {
    let view = cx.weak_entity();
    let tokens = *Tokens::get(cx);
    let mut frame = div()
        .relative()
        .w_full()
        .aspect_ratio(16. / 10.)
        .rounded(px(12.))
        .overflow_hidden()
        .bg(tokens.surface_raised);
    if failed {
        frame = frame
            .flex()
            .items_center()
            .justify_center()
            .child(text!(t!("customise.retry")));
    }
    frame
        .child(
            canvas(
                move |bounds, window, cx| {
                    let visible = window.is_visible() && window.content_mask().bounds.intersects(&bounds);
                    if !visible || (preview.is_none() && !failed) {
                        let _ = view.update(cx, |page, cx| page.visibility(id, visible, cx));
                    }
                    if !visible {
                        return None;
                    }
                    let mut element = preview.as_ref()?.draw(cover, bounds, window, cx);
                    element.prepaint_as_root(bounds.origin, bounds.size.map(AvailableSpace::Definite), window, cx);
                    Some(element)
                },
                |_, element, window, cx| {
                    if let Some(mut element) = element {
                        element.paint(window, cx);
                    }
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

impl Mini {
    pub(super) fn new(home: Arc<HomeSlice>, ui: &UiCx) -> Rc<Self> {
        let skin = stage::resolve(&home, &ui.engine.slices().theme.borrow());
        Rc::new(Self { home, skin })
    }

    fn draw(&self, cover_id: Option<CoverId>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> AnyElement {
        let area = StageArea::new(&self.home, bounds);
        let doc = &self.home.doc;
        let mut root = div().relative().size_full().overflow_hidden();
        if doc.scene.art == ArtRef::Cover {
            root = root.child(veil());
        } else if let ArtState::Ready { path, .. } = &self.home.scene {
            root = root.child(
                at(area.scene, bounds).child(small_picture(path.clone()).size_full().object_fit(ObjectFit::Cover)),
            );
        }
        if doc.scene.dim > 0. {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(black().opacity(doc.scene.dim.clamp(0., 1.))),
            );
        }
        let mut hero = match &self.home.hero {
            ArtState::Ready { path, .. } => draw_hero(path, area.character, bounds),
            _ => None,
        };
        let layout = editor::layout(doc, area.kind);
        for (index, placed) in area.tiles.iter().enumerate() {
            if index == area.hero_index {
                root = root.children(hero.take());
            }
            if let Some(tile) = layout.tiles.iter().find(|tile| tile.id == placed.id) {
                root = root.child(self.draw_tile(placed.bounds, &area, tile, cover_id, window, cx));
            }
        }
        root.children(hero).into_any_element()
    }

    fn draw_tile(
        &self,
        bounds: Bounds<Pixels>,
        area: &StageArea,
        tile: &Tile,
        cover_id: Option<CoverId>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let look = self.skin.tile(&tile.style);
        let folder = self.home.doc.skin.id.strip_prefix("aurestia.");
        let side = bounds.size.width.min(bounds.size.height).as_f32();
        let widget = tile.widget.as_str();
        let mut cell = at(bounds, area.bounds).opacity(look.opacity).child(material::surface(
            &look,
            bounds,
            area.solved.unit,
            folder,
            window,
            cx,
        ));
        let mut content = div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center();
        let replacement = crate::tile::emblem(tile) == Some(crate::tile::PICTURE);
        if replacement && let Some(ArtState::Ready { path, .. }) = self.home.pictures.get(&tile.id) {
            content = content.child(
                small_picture(path.clone())
                    .size(px(side * 0.78))
                    .object_fit(ObjectFit::Contain),
            );
        } else if widget == "now-playing" {
            content = content.justify_start().child(cover(cover_id, px(side.max(6.))));
        } else if side >= 12. {
            let sign = crate::tile::layers(tile, &self.skin, None, &look);
            if !sign.is_empty() {
                let span = side * 0.78;
                let tempo = Tempo::new(false, true, false, 0., 120.);
                let layers = decor::layers(&sign, span, span, tempo, colour(look.accent), window, cx);
                content = content.child(div().relative().size(px(span)).child(layers));
            } else if let Some(name) = widget_icon(widget) {
                content = content.child(
                    Icon::new(name)
                        .with_size(gpui_kit::component::Size::Size(px((side * 0.48).clamp(9., 24.))))
                        .text_color(colour(look.ink)),
                );
            }
        }
        if !replacement && let Some(ArtState::Ready { path, .. }) = self.home.pictures.get(&tile.id) {
            cell = cell.child(
                div()
                    .absolute()
                    .inset_0()
                    .overflow_hidden()
                    .child(small_picture(path.clone()).size_full().object_fit(ObjectFit::Cover)),
            );
        }
        cell.child(content).into_any_element()
    }
}

fn draw_hero(path: &str, bounds: Option<Bounds<Pixels>>, parent: Bounds<Pixels>) -> Option<AnyElement> {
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
