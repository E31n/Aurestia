use au_contracts::home::{ArtRef, Corner, FontRef, Paint, SkinFonts, Tile, TileStyle, Variant};
use au_ui_kit::{Tokens, t};
use gpui_kit::{Hsla, SharedString, rgba};

use super::{
    Action,
    fields::{Control, Item, Number, Row},
};

#[derive(Clone, Copy)]
pub(super) enum Look {
    Accent(Option<&'static str>),
    Ground(Ground),
    Size(Option<f32>),
    Variant(Variant),
    Corner(Option<Corner>),
    Opacity(Option<f32>),
}

#[derive(Clone, Copy)]
pub(super) enum Ground {
    Skin,
    Glass,
    Solid,
    None,
}

impl Look {
    pub(super) fn apply(self, style: &mut TileStyle) {
        match self {
            Self::Accent(value) => style.accent = value.map(str::to_owned),
            Self::Size(value) => style.text_scale = value,
            Self::Variant(value) => style.variant = value,
            Self::Corner(value) => style.corner = value,
            Self::Opacity(value) => style.opacity = value,
            Self::Ground(ground) => {
                style.frosted = match ground {
                    Ground::Skin => None,
                    _ => Some(matches!(ground, Ground::Glass)),
                };
                style.fill = match ground {
                    Ground::Skin => None,
                    Ground::Glass | Ground::Solid => Some(Paint::Solid("surface".into())),
                    Ground::None => Some(Paint::Solid("#00000000".into())),
                };
            }
        }
    }

    fn selected(self, tiles: &[Tile]) -> bool {
        tiles.iter().all(|tile| {
            let mut style = tile.style.clone();
            self.apply(&mut style);
            style == tile.style
        })
    }
}

pub(super) fn colours(t: &Tokens, choose: impl Fn(Option<&'static str>) -> (Action, bool)) -> Control {
    let (reset, checked) = choose(None);
    let mut items = vec![Item::new(t!("tile_settings.skin"), reset, checked)];
    // These six values are saved literally, so they stay the same across themes.
    let fixed = |rgb: u32| Hsla::from(rgba((rgb << 8) | 255));
    for (name, label, colour) in [
        ("accent", t!("tile_settings.accent"), t.accent),
        ("viz1", t!("tile_settings.viz-one"), t.viz1),
        ("viz2", t!("tile_settings.viz-two"), t.viz2),
        ("viz3", t!("tile_settings.viz-three"), t.viz3),
        ("#91B798", t!("tile_settings.sage"), fixed(0x91b798)),
        ("#68B6B1", t!("tile_settings.sea"), fixed(0x68b6b1)),
        ("#89ACE1", t!("tile_settings.sky"), fixed(0x89ace1)),
        ("#BAA3DC", t!("tile_settings.lilac"), fixed(0xbaa3dc)),
        ("#DA969F", t!("tile_settings.rose"), fixed(0xda969f)),
        ("#D6AF77", t!("tile_settings.sand"), fixed(0xd6af77)),
    ] {
        let (action, selected) = choose(Some(name));
        items.push(Item {
            label,
            action,
            selected,
            colour: Some(colour),
        });
    }
    Control::Colours(items)
}

fn typefaces(tiles: &[Tile], fonts: &SkinFonts, families: &[String]) -> Control {
    let item = |label, font| {
        let selected = tiles.iter().all(|tile| tile.style.font == font);
        Item::new(label, Action::Font(font), selected)
    };
    let mut items = vec![
        item(t!("tile_settings.skin"), None),
        item(au_ui_kit::font_family().into(), Some(FontRef::default())),
    ];
    for font in [&fonts.body, &fonts.display, &fonts.numeral]
        .into_iter()
        .chain(fonts.label.as_ref())
    {
        if items
            .iter()
            .any(|item| matches!(&item.action, Action::Font(Some(existing)) if existing == font))
        {
            continue;
        }
        let name = if font.file.is_some() && !font.family.is_empty() {
            font.family.as_str()
        } else {
            au_ui_kit::font_family()
        };
        items.push(item(format!("{name} {}", font.weight).into(), Some(font.clone())));
    }
    for family in families {
        items.push(item(
            family.clone().into(),
            Some(FontRef {
                family: family.clone(),
                ..FontRef::default()
            }),
        ));
    }
    // An imported lobby can name a face that is absent on this machine.
    if !items.iter().any(|i| i.selected)
        && let Some(font) = &tiles[0].style.font
        && !font.family.is_empty()
        && tiles.iter().all(|tile| tile.style.font.as_ref() == Some(font))
    {
        items.push(item(font.family.clone().into(), Some(font.clone())));
    }
    Control::Menu(items)
}

fn failed_picture(tiles: &[Tile], home: &au_contracts::engine::HomeSlice) -> bool {
    if tiles.iter().any(|tile| {
        matches!(
            home.pictures.get(&tile.id),
            Some(au_contracts::home::ArtState::Fallback { .. })
        )
    }) {
        return true;
    }
    // The engine keeps a previous good picture visible if its replacement fails.
    // In that case the document path is the only indication of the failure.
    if home.problems.is_empty() {
        return false;
    }
    let layouts = &home.doc.layouts;
    for (name, layout) in [("landscape", &layouts.landscape), ("portrait", &layouts.portrait)] {
        for (i, item) in layout.tiles.iter().enumerate() {
            if item.style.picture.is_some() && tiles.iter().any(|tile| tile.id == item.id) {
                let path = format!("layouts.{name}.tiles[{i}].style.picture");
                if home.problems.iter().any(|p| p.path == path) {
                    return true;
                }
            }
        }
    }
    false
}

fn pictures(tiles: &[Tile], failed: bool) -> Control {
    let all = |picture| tiles.iter().all(|tile| tile.style.picture == picture);
    let mut items = vec![
        Item::new(t!("tile_settings.none"), Action::Picture(None), all(None)),
        Item::new(
            t!("tile_settings.cover"),
            Action::Picture(Some(ArtRef::Cover)),
            all(Some(ArtRef::Cover)),
        ),
    ];
    if let Some(art) = &tiles[0].style.picture
        && *art != ArtRef::Cover
        && all(Some(art.clone()))
    {
        let label = match art {
            ArtRef::File { path } => std::path::Path::new(path)
                .file_name()
                .and_then(|name| name.to_str())
                .map(|name| SharedString::from(name.to_owned())),
            _ => None,
        };
        items.push(Item::new(
            label.unwrap_or_else(|| t!("tile_settings.picture")),
            Action::Picture(Some(art.clone())),
            true,
        ));
    }
    if failed {
        items.push(Item::new(
            t!("tile_settings.retry-picture"),
            Action::RetryPicture,
            false,
        ));
    }
    #[cfg(not(target_family = "wasm"))]
    items.push(Item::new(
        t!("tile_settings.choose-picture"),
        Action::PickPicture { emblem: false },
        false,
    ));
    Control::Menu(items)
}

fn emblems(tiles: &[Tile], skin: &au_contracts::home::Skin, widgets: &au_contracts::engine::WidgetsSlice) -> Control {
    use crate::tile::{EMBLEM, PICTURE, emblem};
    let option = |label, id: Option<&str>| {
        let selected = tiles.iter().all(|tile| emblem(tile) == id);
        Item::new(
            label,
            Action::Set(EMBLEM.into(), id.map(serde_json::Value::from)),
            selected,
        )
    };
    let mut items = vec![option(t!("tile_settings.skin"), None)];
    if tiles.iter().all(|tile| tile.style.picture.is_some()) {
        items.push(option(t!("tile_settings.picture"), Some(PICTURE)));
    }
    if emblem(&tiles[0]) == Some(crate::tile::VECTOR)
        && tiles
            .iter()
            .all(|tile| tile.config.get(EMBLEM) == tiles[0].config.get(EMBLEM))
    {
        items.push(Item::new(
            t!("tile_settings.custom-vector"),
            Action::Set(EMBLEM.into(), tiles[0].config.get(EMBLEM).cloned()),
            true,
        ));
    }
    #[cfg(not(target_family = "wasm"))]
    items.push(Item::new(
        t!("tile_settings.choose-emblem"),
        Action::PickPicture { emblem: true },
        false,
    ));
    let mut signs: Vec<_> = widgets
        .installed
        .iter()
        .filter(|w| {
            let sign = skin.emblems.get(&w.id.0).or(w.emblem.as_ref());
            sign.is_some_and(|s| !s.layers.is_empty()) && !tiles.iter().all(|tile| tile.widget == w.id.0)
        })
        .collect();
    signs.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    items.extend(signs.into_iter().map(|w| option(w.name.clone().into(), Some(&w.id.0))));
    Control::Menu(items)
}

pub(super) fn rows(
    rows: &mut Vec<Row>,
    tiles: &[Tile],
    t: &Tokens,
    home: &au_contracts::engine::HomeSlice,
    families: &[String],
    widgets: &au_contracts::engine::WidgetsSlice,
) {
    let skin = crate::stage::selected(home);
    let item = |label: SharedString, look: Look| Item::new(label, Action::Style(look), look.selected(tiles));
    rows.push(Row::new("look", t!("tile_settings.look"), Control::Heading));
    let variants = [
        (t!("tile_settings.tile"), Variant::Tile),
        (t!("tile_settings.hero"), Variant::Hero),
        (t!("tile_settings.accent"), Variant::Accent),
        (t!("tile_settings.quiet"), Variant::Quiet),
        (t!("tile_settings.bubble"), Variant::Bubble),
        (t!("tile_settings.banner"), Variant::Banner),
        (t!("tile_settings.chip"), Variant::Chip),
        (t!("tile_settings.gauge"), Variant::Gauge),
        (t!("tile_settings.bare"), Variant::Bare),
    ];
    rows.push(Row::new(
        "look-variant",
        t!("tile_settings.variant"),
        Control::Menu(
            variants
                .into_iter()
                .map(|(name, v)| item(name, Look::Variant(v)))
                .collect(),
        ),
    ));
    let accent = colours(t, |value| {
        let look = Look::Accent(value);
        (Action::Style(look), look.selected(tiles))
    });
    rows.push(Row::new("look-accent", t!("tile_settings.accent"), accent));
    rows.push(Row::new(
        "look-ground",
        t!("tile_settings.ground"),
        Control::Menu(vec![
            item(t!("tile_settings.skin"), Look::Ground(Ground::Skin)),
            item(t!("tile_settings.glass"), Look::Ground(Ground::Glass)),
            item(t!("tile_settings.solid"), Look::Ground(Ground::Solid)),
            item(t!("tile_settings.none"), Look::Ground(Ground::None)),
        ]),
    ));
    let failed = failed_picture(tiles, home);
    let label = if failed {
        t!("tile_settings.failed-picture")
    } else {
        t!("tile_settings.picture")
    };
    rows.push(Row::new("look-picture", label, pictures(tiles, failed)));
    rows.push(Row::new(
        "look-emblem",
        t!("tile_settings.emblem"),
        emblems(tiles, skin, widgets),
    ));
    rows.push(Row::new(
        "look-font",
        t!("tile_settings.font"),
        typefaces(tiles, &skin.fonts, families),
    ));
    rows.push(Row::new(
        "look-size",
        t!("tile_settings.text-size"),
        Control::Segments(vec![
            item(t!("tile_settings.smaller"), Look::Size(Some(0.85))),
            item(t!("tile_settings.normal"), Look::Size(None)),
            item(t!("tile_settings.larger"), Look::Size(Some(1.2))),
        ]),
    ));
    rows.push(Row::new(
        "look-corner",
        t!("tile_settings.corner"),
        Control::Menu(vec![
            item(t!("tile_settings.skin"), Look::Corner(None)),
            item(t!("tile_settings.square"), Look::Corner(Some(Corner::Square))),
            item(t!("tile_settings.round"), Look::Corner(Some(Corner::Round))),
            item(t!("tile_settings.cut"), Look::Corner(Some(Corner::Cut))),
        ]),
    ));
    rows.push(Row::new(
        "look-opacity",
        t!("tile_settings.opacity"),
        Control::Number(Number {
            min: 10.,
            max: 100.,
            step: 1.,
            value: f64::from(tiles[0].style.opacity.unwrap_or(1.)) * 100.,
            percent: true,
            opacity: true,
        }),
    ));
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[test]
    fn chosen_vector_replaces_the_sign_and_survives_a_document_round_trip() {
        let mut tile: Tile =
            serde_json::from_value(serde_json::json!({"id":"one","widget":"queues","rect":[0,0,20,12]})).expect("tile");
        let sign =
            au_home::emblem::from_svg(r#"<svg viewBox="0 0 10 10"><path d="M1 2L3 4Z"/></svg>"#).expect("valid path");
        Action::Set(crate::tile::EMBLEM.into(), Some(serde_json::json!(sign))).apply(&mut tile);
        let tile: Tile = serde_json::from_value(serde_json::to_value(tile).expect("save")).expect("restore");
        let skin = au_theme::skin::ResolvedSkin::new(&Default::default(), &Default::default());
        let drawn = crate::tile::layers(&tile, &skin, None, &skin.tile(&tile.style));
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].layer.path, "M 10 20L 30 40Z");
        assert!(tile.style.picture.is_none());
    }

    #[gpui_kit::test]
    fn installed_font_is_a_tile_override(cx: &mut TestAppContext) {
        cx.update(au_ui_kit::init);
        let mut tile: Tile =
            serde_json::from_value(serde_json::json!({"id":"one","widget":"queues","rect":[0,0,20,12]})).expect("tile");
        let families = ["Test Family".to_owned()];
        let fonts = SkinFonts::default();
        let Control::Menu(items) = typefaces(std::slice::from_ref(&tile), &fonts, &families) else {
            panic!("font menu")
        };
        items.last().expect("local font").action.apply(&mut tile);
        let font = tile.style.font.as_ref().expect("saved font");
        assert_eq!(font.family, "Test Family");
        assert!(font.file.is_none());
        cx.update(|cx| assert_eq!(crate::tile::family(font, true, None, cx), font.family));
        items[0].action.apply(&mut tile);
        assert_eq!(tile.style.font, None);
    }
}
