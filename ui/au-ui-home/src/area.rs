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
    /// Back to front. The solver groups neighbours, so its output order isn't the paint order.
    pub tiles: Vec<TileArea>,
}

fn dimensions(art: &ArtState, fallback: (f32, f32)) -> (f32, f32) {
    match art {
        ArtState::Ready { width, height, .. } if *width > 0 && *height > 0 => (*width as f32, *height as f32),
        _ => fallback,
    }
}

/// `part` of `block`, when the block grows from the nearer edge of the window, or from its middle.
fn grow(part: Bounds<Pixels>, block: Bounds<Pixels>, window: Bounds<Pixels>, zoom: f32) -> Bounds<Pixels> {
    let fixed = |from: Pixels, to: Pixels, low: Pixels, high: Pixels| {
        let (before, after) = (from - low, high - to);
        if (before - after).abs() < (high - low) * 0.1 {
            (from + to) / 2.
        } else if before < after {
            from
        } else {
            to
        }
    };
    let x = fixed(block.origin.x, block.right(), window.origin.x, window.right());
    let y = fixed(block.origin.y, block.bottom(), window.origin.y, window.bottom());
    Bounds {
        origin: point(x + (part.origin.x - x) * zoom, y + (part.origin.y - y) * zoom),
        size: size(part.size.width * zoom, part.size.height * zoom),
    }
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
            tiles,
        }
    }

    /// The tiles follow the zoom of the app as far as there is room: every block grows from the edge it belongs to,
    /// until it would leave the window or reach another one. The lobby is not changed, so an editor must not use this.
    pub fn zoomed(mut self, zoom: f32) -> Self {
        let blocks = self.blocks();
        let touch = |a: &Bounds<Pixels>, b: &Bounds<Pixels>| a.intersects(b);
        let fits = |zoom: f32| {
            let grown: Vec<_> = blocks.iter().map(|(_, r)| grow(*r, *r, self.bounds, zoom)).collect();
            grown.iter().enumerate().all(|(i, a)| {
                let inside = a.origin.x >= self.bounds.origin.x
                    && a.origin.y >= self.bounds.origin.y
                    && a.right() <= self.bounds.right()
                    && a.bottom() <= self.bounds.bottom();
                inside && (0..i).all(|j| !touch(a, &grown[j]) || touch(&blocks[i].1, &blocks[j].1))
            })
        };
        let mut zoom = zoom;
        while zoom > 1. && !fits(zoom) {
            zoom = (zoom - 0.02).max(1.);
        }
        let place = self.bounds;
        for tile in &mut self.tiles {
            if let Some((_, block)) = blocks.iter().find(|(id, _)| *id == tile.block) {
                tile.bounds = grow(tile.bounds, *block, place, zoom);
            }
        }
        self.solved.unit *= zoom;
        self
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
        self.solved.unit.max(8.)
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
