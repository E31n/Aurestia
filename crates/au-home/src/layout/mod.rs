//! Where every tile goes.
//!
//! A port of `plan/tools/lobby.py`, which is the reference: `f64` inside, `f32` at the edge.

use au_contracts::home::{Layout, LayoutKind, PinX, PinY, Point, Tile};

const LANDSCAPE: (f64, f64) = (160.0, 90.0);
const PORTRAIT: (f64, f64) = (90.0, 160.0);
/// Tiles at most this many canvas units apart belong to one block.
const GAP: f64 = 3.0;
const SHARED: f64 = 0.15;

/// Which canvas fits the window: portrait only when it is taller than wide.
pub fn orientation(w: f32, h: f32) -> LayoutKind {
    if h > w {
        LayoutKind::Portrait
    } else {
        LayoutKind::Landscape
    }
}

/// A solved lobby: one canvas unit in pixels and where every visible tile lands.
#[derive(Clone, Debug, PartialEq)]
pub struct Solved {
    pub unit: f32,
    pub tiles: Vec<Placed>,
    /// Pixel offset from the scaled canvas of each block, in block order.
    offsets: Vec<[f64; 2]>,
}

/// One tile placed in the window, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Placed {
    pub id: String,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Index of the block the tile moves with.
    pub block: u16,
}

type Rect64 = [f64; 4];

fn canvas(kind: LayoutKind) -> (f64, f64) {
    match kind {
        LayoutKind::Portrait => PORTRAIT,
        _ => LANDSCAPE,
    }
}

fn rect64(tile: &Tile) -> Rect64 {
    let rect = tile.rect;
    [
        f64::from(rect.x),
        f64::from(rect.y),
        f64::from(rect.w),
        f64::from(rect.h),
    ]
}

fn near(a: Rect64, b: Rect64) -> bool {
    let dx = (b[0] - (a[0] + a[2])).max(a[0] - (b[0] + b[2])).max(0.0);
    let dy = (b[1] - (a[1] + a[3])).max(a[1] - (b[1] + b[3])).max(0.0);
    dx <= GAP && dy <= GAP
}

/// Tiles that touch or nearly touch move together. A tile with its own pin stands alone.
fn blocks<'a>(tiles: impl Iterator<Item = &'a Tile>) -> Vec<Vec<&'a Tile>> {
    let mut out: Vec<Vec<&'a Tile>> = Vec::new();
    for tile in tiles {
        let loose = tile.pin.is_none();
        let mut merged: Vec<&'a Tile> = Vec::new();
        let mut kept: Vec<Vec<&'a Tile>> = Vec::new();
        for block in out {
            let touching = loose
                && block
                    .iter()
                    .any(|other| other.pin.is_none() && near(rect64(other), rect64(tile)));
            if touching {
                merged.extend(block);
            } else {
                kept.push(block);
            }
        }
        merged.push(tile);
        kept.push(merged);
        out = kept;
    }
    out
}

enum Side {
    Before,
    Middle,
    After,
}

/// The nearer edge. Roughly equal distances mean the middle.
fn edge(before: f64, after: f64, size: f64, slack: f64) -> Side {
    if (before - after).abs() <= size * slack {
        Side::Middle
    } else if before < after {
        Side::Before
    } else {
        Side::After
    }
}

fn block_pin(block: &[&Tile], cw: f64, ch: f64) -> (PinX, PinY) {
    if let Some(pin) = block.first().and_then(|tile| tile.pin) {
        return (pin.x, pin.y);
    }
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    for tile in block {
        let rect = rect64(tile);
        x0 = x0.min(rect[0]);
        y0 = y0.min(rect[1]);
        x1 = x1.max(rect[0] + rect[2]);
        y1 = y1.max(rect[1] + rect[3]);
    }
    let x = match edge(x0, cw - x1, cw, 0.10) {
        Side::Before => PinX::Left,
        Side::Middle => PinX::Center,
        Side::After => PinX::Right,
    };
    let y = match edge(y0, ch - y1, ch, 0.15) {
        Side::Before => PinY::Top,
        Side::Middle => PinY::Middle,
        Side::After => PinY::Bottom,
    };
    (x, y)
}

/// Free space taken on each side. Unknown future pins behave like left or top.
fn shift_x(pin: PinX) -> f64 {
    match pin {
        PinX::Center => 0.5,
        PinX::Right => 1.0,
        _ => 0.0,
    }
}

fn shift_y(pin: PinY) -> f64 {
    match pin {
        PinY::Middle => 0.5,
        PinY::Bottom => 1.0,
        _ => 0.0,
    }
}

/// Places every visible tile of `layout` in a `w` × `h` window.
pub fn solve(layout: &Layout, kind: LayoutKind, w: f32, h: f32) -> Solved {
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return Solved {
            unit: 0.,
            tiles: Vec::new(),
            offsets: Vec::new(),
        };
    }
    let (cw, ch) = canvas(kind);
    let u = (f64::from(w) / cw).min(f64::from(h) / ch);
    let extra_x = f64::from(w) - cw * u;
    let extra_y = f64::from(h) - ch * u;
    let mut tiles = Vec::new();
    let mut offsets = Vec::new();
    for (index, block) in blocks(layout.tiles.iter().filter(|tile| !tile.hidden))
        .into_iter()
        .enumerate()
    {
        let (pin_x, pin_y) = block_pin(&block, cw, ch);
        // Split the first part of the spare room evenly to preserve gaps between blocks.
        let loose = block.first().is_some_and(|tile| tile.pin.is_none());
        let offset = |room: f64, tight: bool, shift: f64| {
            let shared = if loose && tight {
                room.min(SHARED * cw.min(ch) * u)
            } else {
                0.0
            };
            shared / 2.0 + (room - shared) * shift
        };
        let offset_x = offset(extra_x, cw < ch, shift_x(pin_x));
        let offset_y = offset(extra_y, ch < cw, shift_y(pin_y));
        let grow_x = if matches!(pin_x, PinX::Stretch) { extra_x } else { 0.0 };
        let grow_y = if matches!(pin_y, PinY::Stretch) { extra_y } else { 0.0 };
        let block_id = u16::try_from(index).unwrap_or(u16::MAX);
        for tile in block {
            let [x, y, tw, th] = rect64(tile);
            tiles.push(Placed {
                id: tile.id.clone(),
                x: (x * u + offset_x) as f32,
                y: (y * u + offset_y) as f32,
                w: (tw * u + grow_x) as f32,
                h: (th * u + grow_y) as f32,
                block: block_id,
            });
        }
        offsets.push([offset_x, offset_y]);
    }
    Solved {
        unit: u as f32,
        tiles,
        offsets,
    }
}

/// Converts a point in the window back to canvas units for the block it belongs to.
pub fn to_canvas(solved: &Solved, block: u16, x: f32, y: f32) -> Point {
    if solved.unit <= 0. {
        return Point::default();
    }
    let [offset_x, offset_y] = solved.offsets.get(usize::from(block)).copied().unwrap_or([0.0, 0.0]);
    let unit = f64::from(solved.unit);
    Point {
        x: ((f64::from(x) - offset_x) / unit) as f32,
        y: ((f64::from(y) - offset_y) / unit) as f32,
    }
}
