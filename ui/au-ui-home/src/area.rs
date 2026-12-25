//! A single coordinate system for drawing, editing and input. Bounds are window pixels.

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtRef, ArtState, LayoutKind};
use au_home::layout::{Solved, orientation, solve};
use gpui_kit::{Bounds, Div, Pixels, Point, Styled as _, div, point, px, size};

#[derive(Clone, Debug)]
pub struct TileArea {
    pub id: String,
    pub bounds: Bounds<Pixels>,
    pub block: u16,
    pub reading_order: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit<'a> {
    Tile { id: &'a str, block: u16 },
    Character,
    Scene,
}

#[derive(Clone, Debug)]
pub struct StageArea {
    pub bounds: Bounds<Pixels>,
    pub scene: Bounds<Pixels>,
    pub character: Option<Bounds<Pixels>>,
    /// Count in the visible, solved list. Hidden entries have already been accounted for.
    pub hero_index: usize,
    pub(crate) hero_image: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    pub kind: LayoutKind,
    pub solved: Solved,
    pub(crate) window_zoom: f32,
    /// Back to front. The solver groups neighbours, so its output order isn't the paint order.
    pub tiles: Vec<TileArea>,
}

fn dimensions(art: &ArtState, fallback: (f32, f32)) -> (f32, f32) {
    match art {
        ArtState::Ready { width, height, .. } if *width > 0 && *height > 0 => (*width as f32, *height as f32),
        _ => fallback,
    }
}

fn anchor(block: Bounds<Pixels>, window: Bounds<Pixels>) -> Point<Pixels> {
    let left = block.origin.x - window.origin.x;
    let right = window.right() - block.right();
    let x = if (left - right).abs() <= window.size.width * 0.1 {
        window.center().x
    } else if left < right {
        window.origin.x
    } else {
        window.right()
    };
    point(x, window.center().y)
}

fn grow(tile: Bounds<Pixels>, fixed: Point<Pixels>, factor: f32) -> Bounds<Pixels> {
    let delta = tile.origin - fixed;
    Bounds {
        origin: fixed + point(delta.x * factor, delta.y * factor),
        size: size(tile.size.width * factor, tile.size.height * factor),
    }
}

fn margin_limit(tile: Bounds<Pixels>, fixed: Point<Pixels>, window: Bounds<Pixels>) -> f32 {
    let edges = [
        (tile.origin.x - window.origin.x, fixed.x - tile.origin.x),
        (window.right() - tile.right(), tile.right() - fixed.x),
        (tile.origin.y - window.origin.y, fixed.y - tile.origin.y),
        (window.bottom() - tile.bottom(), tile.bottom() - fixed.y),
    ];
    let margin = edges
        .iter()
        .map(|(space, _)| space.as_f32())
        .fold(f32::INFINITY, f32::min);
    edges
        .into_iter()
        .filter(|(_, rate)| *rate > px(0.))
        .map(|(space, rate)| 1. + (space.as_f32() - margin) / rate.as_f32())
        .fold(f32::INFINITY, f32::min)
}

fn distance(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let dx = (a.origin.x - b.right()).max(b.origin.x - a.right()).max(px(0.));
    let dy = (a.origin.y - b.bottom()).max(b.origin.y - a.bottom()).max(px(0.));
    dx.as_f32().hypot(dy.as_f32())
}

impl StageArea {
    pub fn new(home: &HomeSlice, bounds: Bounds<Pixels>) -> Self {
        let w = bounds.size.width.as_f32();
        let h = bounds.size.height.as_f32();
        let kind = orientation(w, h);
        let layouts = &home.doc.layouts;
        let layout = if kind == LayoutKind::Portrait {
            &layouts.portrait
        } else {
            &layouts.landscape
        };
        let solved = solve(layout, kind, w, h);
        let mut tiles = Vec::new();
        let mut hero_index = 0;
        for (i, tile) in layout.tiles.iter().enumerate().filter(|(_, tile)| !tile.hidden) {
            if let Some(p) = solved.tiles.iter().find(|p| p.id == tile.id) {
                hero_index += usize::from(i < usize::from(layout.hero_index));
                tiles.push(TileArea {
                    id: p.id.clone(),
                    bounds: Bounds {
                        origin: bounds.origin + point(px(p.x), px(p.y)),
                        size: size(px(p.w), px(p.h)),
                    },
                    block: p.block,
                    reading_order: 0,
                });
            }
        }
        let mut reading: Vec<_> = tiles.iter_mut().collect();
        reading.sort_by(|a, b| {
            let (a, b) = (a.bounds.origin, b.bounds.origin);
            a.y.as_f32()
                .total_cmp(&b.y.as_f32())
                .then_with(|| a.x.as_f32().total_cmp(&b.x.as_f32()))
        });
        for (i, tile) in reading.into_iter().enumerate() {
            tile.reading_order = i;
        }
        let scene = &home.doc.scene;
        let dims = if scene.art == ArtRef::Cover {
            (1., 1.)
        } else {
            dimensions(&home.scene, (16., 9.))
        };
        let scene = crate::scene::fit(scene, bounds, dims);
        let character = home.doc.hero.as_ref().map(|hero| {
            let (iw, ih) = if hero.art == ArtRef::Cover {
                (1., 1.)
            } else {
                dimensions(&home.hero, (3., 5.))
            };
            let height = hero.height.clamp(0.05, 16.) * h;
            let width = height * iw / ih;
            Bounds {
                origin: bounds.origin + point(px(hero.anchor.x * w - width / 2.), px(hero.anchor.y * h - height)),
                size: size(px(width), px(height)),
            }
        });
        Self {
            bounds,
            scene,
            character,
            hero_index,
            hero_image: None,
            kind,
            solved,
            window_zoom: 1.,
            tiles,
        }
    }

    /// The editor uses the original solver coordinates. Only the displayed lobby scales.
    pub fn zoomed(mut self, zoom: f32) -> Self {
        self.window_zoom = zoom;
        if zoom == 1. {
            return self;
        }
        let blocks = self.blocks();
        let anchors: Vec<_> = self
            .tiles
            .iter()
            .map(|tile| {
                let block = blocks
                    .iter()
                    .find(|(id, _)| *id == tile.block)
                    .map_or(tile.bounds, |(_, rect)| *rect);
                anchor(block, self.bounds)
            })
            .collect();
        let factor = if zoom < 1. {
            zoom
        } else {
            self.zoom_limit(&anchors, zoom)
        };
        if factor != 1. {
            for (tile, fixed) in self.tiles.iter_mut().zip(anchors) {
                tile.bounds = grow(tile.bounds, fixed, factor);
            }
            self.solved.unit *= factor;
        }
        self
    }

    fn zoom_limit(&self, anchors: &[Point<Pixels>], wanted: f32) -> f32 {
        let factor = self.tiles.iter().zip(anchors).fold(wanted, |limit, (tile, fixed)| {
            limit.min(margin_limit(tile.bounds, *fixed, self.bounds))
        });
        if factor == 1. {
            return factor;
        }
        let grown: Vec<_> = self
            .tiles
            .iter()
            .zip(anchors)
            .map(|(tile, fixed)| grow(tile.bounds, *fixed, factor))
            .collect();
        for (i, a) in self.tiles.iter().enumerate() {
            for (j, b) in self.tiles[..i].iter().enumerate() {
                if anchors[i] == anchors[j] {
                    continue;
                }
                // The distance between moving rectangles is convex. If it shrank at the limit,
                // every intermediate enlargement also brings the tiles too close.
                if distance(grown[i], grown[j]) < distance(a.bounds, b.bounds)
                    || (grown[i].intersects(&grown[j]) && !a.bounds.intersects(&b.bounds))
                {
                    return 1.;
                }
            }
        }
        factor
    }

    fn blocks(&self) -> Vec<(u16, Bounds<Pixels>)> {
        let mut blocks: Vec<(u16, Bounds<Pixels>)> = Vec::new();
        for tile in &self.tiles {
            match blocks.iter_mut().find(|(id, _)| *id == tile.block) {
                Some((_, all)) => *all = all.union(&tile.bounds),
                None => blocks.push((tile.block, tile.bounds)),
            }
        }
        blocks
    }

    /// Use this for a drag preview too. Nothing in the document or the solver changes.
    pub fn place(&mut self, id: &str, bounds: Bounds<Pixels>) {
        if let Some(tile) = self.tiles.iter_mut().find(|t| t.id == id) {
            tile.bounds = bounds;
        }
    }

    pub fn hit(&self, at: Point<Pixels>, touch: bool) -> Option<Hit<'_>> {
        if !self.bounds.contains(&at) {
            return None;
        }
        let mut best = None;
        let mut distance = f32::INFINITY;
        let character = self
            .character
            .is_some_and(|bounds| crate::scene::hero_hit(bounds, at, self.hero_image.as_deref()));
        for (index, tile) in self.tiles.iter().enumerate().rev() {
            if index < self.hero_index && character {
                return Some(Hit::Character);
            }
            let r = tile.bounds;
            let hit = Hit::Tile {
                id: &tile.id,
                block: tile.block,
            };
            if r.contains(&at) {
                return Some(hit);
            }
            if touch {
                let dx = (at.x - r.center().x).as_f32().abs();
                let dy = (at.y - r.center().y).as_f32().abs();
                let (hw, hh) = (r.size.width.as_f32() / 2., r.size.height.as_f32() / 2.);
                if dx <= hw.max(22.) && dy <= hh.max(22.) {
                    let d = (dx - hw).max(0.).powi(2) + (dy - hh).max(0.).powi(2);
                    if d < distance {
                        distance = d;
                        best = Some(hit);
                    }
                }
            }
        }
        Some(if character {
            Hit::Character
        } else {
            best.unwrap_or(Hit::Scene)
        })
    }

    pub fn content_unit(&self) -> f32 {
        let least = if self.kind == LayoutKind::Portrait { 8. } else { 6. };
        self.solved.unit.max(least / self.window_zoom.max(1.))
    }
}

pub(crate) fn at(bounds: Bounds<Pixels>, parent: Bounds<Pixels>) -> Div {
    let offset = bounds.origin - parent.origin;
    div()
        .absolute()
        .left(offset.x)
        .top(offset.y)
        .w(bounds.size.width)
        .h(bounds.size.height)
}
