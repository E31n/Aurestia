//! Drawing data shared by the stage and the Android bridge.

use std::collections::BTreeMap;

use au_contracts::home::{
    AccentBar, ArtRef, Corner, Emblem, FontRef, IconStyle, Layer, Ornament, Pin, Point, Size, SkinFonts, SkinMotion,
    Texture, TileLook, TileStyle, Variant,
};
use au_contracts::theme::{Rgba, ThemeTokens};

use super::art::{EMBLEM_LIMIT, issues};
use super::color::{DrawnPaint, checked, lookup, paint};
use super::shape::{DrawnCutout, cutout};
use super::{Skin, SkinProblem, problem};
use crate::tokens::words_on;

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnStroke {
    pub color: Rgba,
    pub width: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnLayer {
    /// Original geometry and animation. Use the resolved colour below for drawing.
    pub layer: Layer,
    pub color: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnOrnament {
    pub layers: Vec<DrawnLayer>,
    pub at: Pin,
    pub offset: Point,
    pub size: Size,
    pub outside: bool,
    /// Of the tile it lies on, so that it can follow the edges.
    pub lean: Option<[Point; 4]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnTile {
    pub fill: DrawnPaint,
    pub picture: Option<ArtRef>,
    pub ink: Rgba,
    pub ink_muted: Rgba,
    /// The accent, or the ink where the accent would vanish in the fill.
    pub accent: Rgba,
    /// What can be read on `accent`.
    pub accent_ink: Rgba,
    pub border: Option<DrawnStroke>,
    pub corner: Corner,
    pub corner_size: f32,
    pub texture: Option<Texture>,
    pub shadow: f32,
    pub frosted: bool,
    pub lean: Option<[Point; 4]>,
    pub glow: Option<DrawnStroke>,
    pub cutout: bool,
    pub mirror: bool,
    pub opacity: f32,
    pub pad: f32,
    pub font: FontRef,
    pub text_scale: f32,
    pub ornaments: Vec<DrawnOrnament>,
    pub warnings: Vec<SkinProblem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnBadge {
    pub fill: DrawnPaint,
    pub ink: Rgba,
    pub corner: Corner,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawnGauge {
    pub fill: Rgba,
    pub track: Rgba,
    pub width: f32,
    pub round: bool,
}

#[derive(Clone, Debug)]
pub struct ResolvedSkin {
    pub looks: BTreeMap<Variant, DrawnTile>,
    pub fonts: SkinFonts,
    pub bar: AccentBar,
    pub icon: IconStyle,
    pub badge: DrawnBadge,
    pub gauge: DrawnGauge,
    pub motion: SkinMotion,
    pub emblems: BTreeMap<String, Vec<DrawnLayer>>,
    pub cutout: Option<DrawnCutout>,
    pub sfx: BTreeMap<String, String>,
    tokens: ThemeTokens,
}

fn layers(input: &[Layer], t: &ThemeTokens, limit: usize) -> Vec<DrawnLayer> {
    input
        .iter()
        .filter(|layer| issues(layer).next().is_none())
        .take(limit)
        .map(|layer| DrawnLayer {
            color: lookup(&layer.color, t).unwrap_or(t.ink),
            layer: layer.clone(),
        })
        .collect()
}

fn ornament(item: &Ornament, t: &ThemeTokens) -> DrawnOrnament {
    DrawnOrnament {
        layers: layers(&item.layers, t, 24),
        at: item.at,
        offset: item.offset,
        size: item.size,
        outside: item.outside,
        lean: None,
    }
}

fn draw(look: &TileLook, t: &ThemeTokens, font: &FontRef) -> DrawnTile {
    let mut warnings = Vec::new();
    let fill = paint(&look.fill, t, "fill", &mut warnings);
    let ink = checked(&look.ink, t, "ink", &mut warnings);
    let muted = checked(&look.ink_muted, t, "inkMuted", &mut warnings);
    // On the scene itself the skin alone knows what can be read.
    let words = |ink| {
        if fill.is_clear() {
            ink
        } else {
            fill.text(ink, t.background)
        }
    };
    let (ink, ink_muted) = (words(ink), words(muted));
    let (accent, accent_ink) = if fill.shows(t.accent, t.background) {
        (t.accent, t.accent_ink)
    } else {
        (ink, fill.solid(t.background))
    };
    DrawnTile {
        ink,
        ink_muted,
        accent,
        accent_ink,
        fill,
        picture: None,
        border: look.border.as_ref().map(|stroke| DrawnStroke {
            color: checked(&stroke.color, t, "border.color", &mut warnings),
            width: stroke.width,
        }),
        corner: look.corner,
        corner_size: look.corner_size,
        texture: look.texture.clone(),
        shadow: look.shadow,
        frosted: look.frosted,
        lean: look.lean,
        glow: look.glow.as_ref().map(|glow| DrawnStroke {
            color: checked(&glow.color, t, "glow.color", &mut warnings),
            width: glow.width,
        }),
        cutout: look.cutout,
        mirror: look.mirror,
        opacity: 1.0,
        pad: 0.0,
        font: font.clone(),
        text_scale: 1.0,
        ornaments: Vec::new(),
        warnings,
    }
}

impl ResolvedSkin {
    /// Resolve once when the theme or cover changes. Animation never parses a colour.
    pub fn new(skin: &Skin, t: &ThemeTokens) -> Self {
        let mut looks = BTreeMap::new();
        for (&variant, look) in &skin.looks {
            let mut tile = draw(look, t, &skin.fonts.body);
            if let Some(items) = skin.ornaments.get(&variant) {
                tile.ornaments = items.iter().map(|item| ornament(item, t)).collect();
            }
            looks.insert(variant, tile);
        }
        // Also accept an incomplete document while the user is editing it.
        looks
            .entry(Variant::Tile)
            .or_insert_with(|| draw(&Skin::default().looks[&Variant::Tile], t, &skin.fonts.body));
        let badge = &skin.badge;
        let fill = paint(&badge.fill, t, "badge.fill", &mut Vec::new());
        let ink = lookup(&badge.ink, t).unwrap_or(t.accent_ink);
        let gauge = &skin.gauge;
        Self {
            looks,
            tokens: *t,
            fonts: skin.fonts.clone(),
            bar: skin.bar.clone(),
            icon: skin.icon.clone(),
            badge: DrawnBadge {
                ink: fill.text(ink, t.background),
                fill,
                corner: badge.corner,
            },
            gauge: DrawnGauge {
                fill: lookup(&gauge.fill, t).unwrap_or(t.accent),
                track: lookup(&gauge.track, t).unwrap_or(t.border),
                width: gauge.width,
                round: gauge.round,
            },
            motion: skin.motion.clone(),
            cutout: skin.cutout.as_ref().and_then(|c| cutout(c, t)),
            emblems: skin
                .emblems
                .iter()
                .map(|(id, emblem)| (id.clone(), layers(&emblem.layers, t, EMBLEM_LIMIT)))
                .collect(),
            sfx: skin.sfx.clone(),
        }
    }

    /// Widget-provided paths pass the same checks and use the same palette.
    pub fn emblem(&self, widget: &str, own: Option<&Emblem>) -> Vec<DrawnLayer> {
        // An empty one means that this skin wants none here.
        if let Some(layers) = self.emblems.get(widget) {
            return layers.clone();
        }
        own.map(|emblem| layers(&emblem.layers, &self.tokens, EMBLEM_LIMIT))
            .unwrap_or_default()
    }

    /// The sign of a widget in the colours of the tile it stands on.
    pub fn sign(&self, widget: &str, own: Option<&Emblem>, on: &DrawnTile) -> Vec<DrawnLayer> {
        let mut drawn = self.emblem(widget, own);
        for item in &mut drawn {
            item.color = match item.layer.color.as_str() {
                "ink" => on.ink,
                "inkMuted" => on.ink_muted,
                "accent" => on.accent,
                "accentInk" => on.accent_ink,
                _ => item.color,
            };
        }
        drawn
    }

    /// Explicit tile colours belong to the user. Preserve them even when contrast is low.
    pub fn tile(&self, style: &TileStyle) -> DrawnTile {
        let mut tile = self
            .looks
            .get(&style.variant)
            .or_else(|| self.looks.get(&Variant::Tile))
            .cloned()
            .unwrap_or_else(|| draw(&Skin::default().looks[&Variant::Tile], &self.tokens, &self.fonts.body));
        let mut t = self.tokens;
        if let Some(name) = &style.accent {
            tile.accent = checked(name, &t, "style.accent", &mut tile.warnings);
            // The usual words, as long as they can be read on the chosen colour.
            let usual = DrawnPaint::Solid(tile.accent).readable(t.accent_ink, t.background);
            tile.accent_ink = if usual { t.accent_ink } else { words_on(tile.accent) };
            t.accent = tile.accent;
        }
        if let Some(fill) = &style.fill {
            tile.fill = paint(fill, &t, "style.fill", &mut tile.warnings);
        }
        if let Some(name) = &style.ink {
            tile.ink = checked(name, &t, "style.ink", &mut tile.warnings);
        }
        if let Some(stroke) = &style.border {
            tile.border = Some(DrawnStroke {
                color: checked(&stroke.color, &t, "style.border.color", &mut tile.warnings),
                width: stroke.width,
            });
        }
        if !tile.fill.readable(tile.ink, t.background) {
            tile.warnings
                .push(problem("style.ink", "ink on fill has contrast below 4.5:1"));
        }
        tile.picture.clone_from(&style.picture);
        tile.corner = style.corner.unwrap_or(tile.corner);
        tile.corner_size = style.corner_size.unwrap_or(tile.corner_size);
        tile.shadow = style.shadow.unwrap_or(tile.shadow);
        tile.frosted = style.frosted.unwrap_or(tile.frosted);
        tile.opacity = style.opacity.unwrap_or(tile.opacity);
        tile.pad = style.pad.unwrap_or(tile.pad);
        if let Some(font) = &style.font {
            tile.font.clone_from(font);
        }
        tile.text_scale = style.text_scale.unwrap_or(tile.text_scale);
        tile.lean = style.lean.or(tile.lean);
        tile.mirror = style.mirror.unwrap_or(tile.mirror);
        for ornament in &mut tile.ornaments {
            ornament.lean = tile.lean;
        }
        tile
    }
}
