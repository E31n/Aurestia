use au_contracts::home::{Paint, Tile, TileStyle};
use au_ui_kit::{Tokens, t};
use gpui_kit::{Hsla, rgba};

use super::{Action, draw::Pill};

#[derive(Clone, Copy)]
pub(super) enum Look {
    Accent(Option<&'static str>),
    Ground(Ground),
    Size(Option<f32>),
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
            Self::Ground(ground) => {
                // Keep the contents visible even when the ground is clear.
                style.opacity = None;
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

pub(super) fn colours(pills: &mut Vec<Pill>, t: &Tokens, choose: impl Fn(Option<&'static str>) -> (Action, bool)) {
    let (reset, checked) = choose(None);
    pills.push(Pill::new("skin", t!("tile_settings.skin"), reset).checked(checked));
    let mut drawn = Vec::new();
    let fixed = |rgb: u32| Hsla::from(rgba((rgb << 8) | 255));
    for (name, label, color) in [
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
        // In many themes the colours of the visualizer are the accent again.
        if drawn.contains(&color) {
            continue;
        }
        drawn.push(color);
        let (action, selected) = choose(Some(name));
        pills.push(
            Pill::new(format!("colour-{name}"), label, action)
                .swatch(color)
                .checked(selected),
        );
    }
}

pub(super) fn options(pills: &mut Vec<Pill>, tiles: &[Tile], t: &Tokens) {
    colours(pills, t, |value| {
        let look = Look::Accent(value);
        (Action::Style(look), look.selected(tiles))
    });
    pills.push(Pill::heading("ground", t!("tile_settings.ground")));
    for (id, title, ground) in [
        ("skin", t!("tile_settings.skin"), Ground::Skin),
        ("glass", t!("tile_settings.glass"), Ground::Glass),
        ("solid", t!("tile_settings.solid"), Ground::Solid),
        ("none", t!("tile_settings.none"), Ground::None),
    ] {
        let look = Look::Ground(ground);
        pills.push(Pill::new(format!("ground-{id}"), title, Action::Style(look)).checked(look.selected(tiles)));
    }
    pills.push(Pill::heading("size", t!("tile_settings.text-size")));
    for (id, title, scale) in [
        ("smaller", t!("tile_settings.smaller"), Some(0.85)),
        ("normal", t!("tile_settings.normal"), None),
        ("larger", t!("tile_settings.larger"), Some(1.2)),
    ] {
        let look = Look::Size(scale);
        pills.push(Pill::new(format!("size-{id}"), title, Action::Style(look)).checked(look.selected(tiles)));
    }
}
