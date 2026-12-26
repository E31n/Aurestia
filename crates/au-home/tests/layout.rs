//! Tile placement against the reference numbers and the layout rules.
#![cfg(test)]

use std::collections::BTreeMap;

use au_contracts::home::{HomeDoc, Layout, LayoutKind, Pin, PinX, PinY, Rect, Tile, TileActions, TileStyle};
use au_home::layout::{Placed, Solved, orientation, solve, to_canvas};
use serde::Deserialize;

const PIXEL_EPS: f32 = 0.01;
const UNIT_EPS: f32 = 0.001;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Golden {
    tolerance_px: f32,
    cases: Vec<GoldenCase>,
}

#[derive(Deserialize)]
struct GoldenCase {
    size: [f32; 2],
    layout: LayoutKind,
    blocks: Vec<Vec<String>>,
    tiles: BTreeMap<String, [f32; 4]>,
}

#[test]
fn collapsed_window_has_no_hit_targets_or_invalid_coordinates() {
    let layout = signal_lobby().layouts.landscape;
    for (w, h) in [
        (0., 640.),
        (1024., 0.),
        (-1., 1.),
        (f32::INFINITY, 900.),
        (300., f32::NAN),
    ] {
        let solved = solve(&layout, LayoutKind::Landscape, w, h);
        assert!(solved.tiles.is_empty());
        assert_eq!(solved.unit, 0.);
        assert_eq!(to_canvas(&solved, 0, 1., 2.), Default::default());
    }
}

fn signal_lobby() -> HomeDoc {
    serde_json::from_str(include_str!("../../../plan/contracts/golden/signal-lobby.json"))
        .expect("the reference lobby reads")
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("../../../plan/contracts/golden/layout.json")).expect("the golden layout reads")
}

fn layout_for(doc: &HomeDoc, kind: LayoutKind) -> &Layout {
    match kind {
        LayoutKind::Portrait => &doc.layouts.portrait,
        _ => &doc.layouts.landscape,
    }
}

fn canvas(kind: LayoutKind) -> (f32, f32) {
    match kind {
        LayoutKind::Portrait => (90.0, 160.0),
        _ => (160.0, 90.0),
    }
}

fn tile(id: &str, [x, y, w, h]: [f32; 4]) -> Tile {
    Tile {
        id: id.to_string(),
        widget: "clock".to_string(),
        rect: Rect { x, y, w, h },
        pin: None,
        style: TileStyle::default(),
        config: serde_json::json!({}),
        actions: TileActions::default(),
        hidden: false,
        locked: false,
    }
}

fn visible_tiles(layout: &Layout) -> BTreeMap<&str, &Tile> {
    layout
        .tiles
        .iter()
        .filter(|tile| !tile.hidden)
        .map(|tile| (tile.id.as_str(), tile))
        .collect()
}

fn find<'a>(solved: &'a Solved, id: &str) -> &'a Placed {
    solved
        .tiles
        .iter()
        .find(|tile| tile.id.as_str() == id)
        .expect("tile is placed")
}

fn assert_close(actual: f32, expected: f32, tolerance: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{what}: got {actual}, expected {expected} within {tolerance}"
    );
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit() as f32
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

fn random_pin(rng: &mut Rng) -> Pin {
    let x = match rng.below(4) {
        0 => PinX::Left,
        1 => PinX::Center,
        2 => PinX::Right,
        _ => PinX::Stretch,
    };
    let y = match rng.below(4) {
        0 => PinY::Top,
        1 => PinY::Middle,
        2 => PinY::Bottom,
        _ => PinY::Stretch,
    };
    Pin { x, y }
}

fn random_layout(rng: &mut Rng, kind: LayoutKind, count: usize) -> Layout {
    let (cw, ch) = canvas(kind);
    let mut tiles = Vec::with_capacity(count);
    for index in 0..count {
        let w = rng.between(6.0, cw * 0.5);
        let h = rng.between(5.0, ch * 0.5);
        let x = rng.between(0.0, cw - w);
        let y = rng.between(0.0, ch - h);
        let mut tile = tile(&format!("t{index}"), [x, y, w, h]);
        if rng.chance(25) {
            tile.pin = Some(random_pin(rng));
        }
        if rng.chance(10) {
            tile.hidden = true;
        }
        tiles.push(tile);
    }
    Layout { tiles, hero_index: 0 }
}

fn random_windows(rng: &mut Rng, count: usize) -> Vec<(f32, f32)> {
    let mut windows = Vec::with_capacity(count);
    for index in 0..count {
        let (w, h) = match index % 4 {
            0 => (rng.between(320.0, 1100.0), rng.between(568.0, 1440.0)),
            1 => (rng.between(1100.0, 5120.0), rng.between(568.0, 1440.0)),
            2 => {
                let w = rng.between(320.0, 900.0);
                let h = rng.between(w.max(568.0) + 1.0, 1440.0);
                (w, h)
            }
            _ => (rng.between(320.0, 5120.0), rng.between(568.0, 1440.0)),
        };
        windows.push((w.round(), h.round()));
    }
    windows
}

#[test]
fn matches_golden() {
    let doc = signal_lobby();
    let golden = golden();
    for case in &golden.cases {
        let [w, h] = case.size;
        let layout = layout_for(&doc, case.layout);
        let solved = solve(layout, case.layout, w, h);
        assert_eq!(solved.tiles.len(), case.tiles.len(), "tile count at {w}x{h}");
        let (cw, ch) = canvas(case.layout);
        assert_close(solved.unit, (w / cw).min(h / ch), golden.tolerance_px, "unit");

        let mut by_block: BTreeMap<u16, Vec<&str>> = BTreeMap::new();
        for placed in &solved.tiles {
            by_block.entry(placed.block).or_default().push(placed.id.as_str());
            let expected = *case
                .tiles
                .get(&placed.id)
                .unwrap_or_else(|| panic!("{} is placed but missing from the golden file", placed.id));
            let actual = [placed.x, placed.y, placed.w, placed.h];
            for index in 0..4 {
                let delta = (actual[index] - expected[index]).abs();
                assert!(
                    delta <= golden.tolerance_px,
                    "{} at {w}x{h}: {actual:?} differs from {expected:?} in slot {index}",
                    placed.id
                );
            }
        }
        let blocks: Vec<Vec<&str>> = by_block.into_values().collect();
        let expected_blocks: Vec<Vec<&str>> = case
            .blocks
            .iter()
            .map(|block| block.iter().map(String::as_str).collect())
            .collect();
        assert_eq!(blocks, expected_blocks, "block order at {w}x{h}");
    }
}

#[test]
fn presets_preserve_gaps_and_stay_inside() {
    for doc in au_home::presets::builtin_presets().expect("built-in lobbies") {
        for (w, h) in [
            (1000., 640.),
            (1280., 752.),
            (1366., 700.),
            (1600., 900.),
            (1658., 1000.),
            (1920., 1000.),
            (2560., 1300.),
        ] {
            check_preset(&doc, w, h);
            check_preset(&doc, h, w);
        }
    }
}

fn check_preset(doc: &HomeDoc, w: f32, h: f32) {
    let kind = orientation(w, h);
    let layout = layout_for(doc, kind);
    let source = visible_tiles(layout);
    let solved = solve(layout, kind, w, h);
    let unit = solved.unit;
    let together = w.min(h) <= 90. * unit * 1.15;
    assert_eq!(solved.tiles.len(), source.len());
    for (i, a) in solved.tiles.iter().enumerate() {
        let ra = source[a.id.as_str()].rect;
        assert!(
            a.x >= -PIXEL_EPS && a.y >= -PIXEL_EPS && a.x + a.w <= w + PIXEL_EPS && a.y + a.h <= h + PIXEL_EPS,
            "{} at {w}x{h}: {a:?}",
            doc.id
        );
        for b in &solved.tiles[..i] {
            let rb = source[b.id.as_str()].rect;
            let dx = (ra.x - rb.x - rb.w).max(rb.x - ra.x - ra.w);
            let dy = (ra.y - rb.y - rb.h).max(rb.y - ra.y - ra.h);
            let gap_x = (a.x - b.x - b.w).max(b.x - a.x - a.w);
            let gap_y = (a.y - b.y - b.h).max(b.y - a.y - a.h);
            if dx >= 0. || dy >= 0. {
                assert!(
                    gap_x >= -PIXEL_EPS || gap_y >= -PIXEL_EPS,
                    "{} at {w}x{h}: {} overlaps {}",
                    doc.id,
                    a.id,
                    b.id
                );
            }
            if together {
                let (gap, designed) = if w < h { (gap_x, dx) } else { (gap_y, dy) };
                assert_close(gap, designed * unit, 0.6, "gap on the short axis");
            }
        }
    }
}

#[test]
fn only_the_room_beyond_fifteen_percent_separates_blocks() {
    let layout = Layout {
        hero_index: 0,
        tiles: vec![tile("near", [5., 5., 5., 5.]), tile("far", [80., 80., 5., 5.])],
    };
    for short in [1034.9_f32, 1035., 1035.1, 1180.] {
        for (w, h) in [(1600., short), (short, 1600.)] {
            let solved = solve(&layout, orientation(w, h), w, h);
            let position = |id| {
                let tile = find(&solved, id);
                if w < h { tile.x } else { tile.y }
            };
            let half = (short.min(1035.) - 900.) / 2.;
            assert_close(position("near"), 50. + half, PIXEL_EPS, "near edge");
            assert_close(position("far"), short - 100. - half, PIXEL_EPS, "far edge");
        }
    }
}

#[test]
fn always_inside() {
    let doc = signal_lobby();
    let mut rng = Rng::new(0x0A11_1E57);
    let mut windows = vec![
        (320.0, 568.0),
        (320.0, 1440.0),
        (5120.0, 568.0),
        (5120.0, 1440.0),
        (640.0, 640.0),
        (412.0, 915.0),
        (820.0, 1180.0),
        (321.25, 568.75),
        (5119.5, 1439.5),
    ];
    windows.extend(random_windows(&mut rng, 48));

    for (win_w, win_h) in windows {
        let kind = orientation(win_w, win_h);
        let mut layouts = vec![layout_for(&doc, kind).clone()];
        for _ in 0..6 {
            let count = 1 + rng.below(20);
            layouts.push(random_layout(&mut rng, kind, count));
        }
        for layout in &layouts {
            let solved = solve(layout, kind, win_w, win_h);
            let visible = visible_tiles(layout);
            assert_eq!(solved.tiles.len(), visible.len(), "one placement per visible tile");
            for placed in &solved.tiles {
                assert!(
                    visible.contains_key(placed.id.as_str()),
                    "{} is placed but hidden or unknown at {win_w}x{win_h}",
                    placed.id
                );
                assert!(
                    placed.x >= -PIXEL_EPS,
                    "{} left the window at {win_w}x{win_h}: x = {}",
                    placed.id,
                    placed.x
                );
                assert!(
                    placed.y >= -PIXEL_EPS,
                    "{} left the window at {win_w}x{win_h}: y = {}",
                    placed.id,
                    placed.y
                );
                assert!(
                    placed.x + placed.w <= win_w + PIXEL_EPS,
                    "{} passed the right edge at {win_w}x{win_h}: {} + {}",
                    placed.id,
                    placed.x,
                    placed.w
                );
                assert!(
                    placed.y + placed.h <= win_h + PIXEL_EPS,
                    "{} passed the bottom edge at {win_w}x{win_h}: {} + {}",
                    placed.id,
                    placed.y,
                    placed.h
                );
            }
        }
    }
}

#[test]
fn blocks_keep_their_distances() {
    let doc = signal_lobby();
    let golden = golden();
    let mut rng = Rng::new(0xB10C_5EED);
    let mut windows: Vec<(f32, f32)> = golden.cases.iter().map(|case| (case.size[0], case.size[1])).collect();
    windows.extend(random_windows(&mut rng, 32));

    for (win_w, win_h) in windows {
        let kind = orientation(win_w, win_h);
        let mut layouts = vec![layout_for(&doc, kind).clone()];
        for _ in 0..4 {
            let count = 2 + rng.below(16);
            layouts.push(random_layout(&mut rng, kind, count));
        }
        for layout in &layouts {
            let solved = solve(layout, kind, win_w, win_h);
            let sources = visible_tiles(layout);
            let unit = solved.unit;
            assert!(unit > 0.0, "unit is positive at {win_w}x{win_h}");
            let mut blocks: BTreeMap<u16, Vec<&Placed>> = BTreeMap::new();
            for placed in &solved.tiles {
                blocks.entry(placed.block).or_default().push(placed);
            }
            for tiles in blocks.values() {
                for (index, tile) in tiles.iter().enumerate() {
                    let source = sources
                        .get(tile.id.as_str())
                        .unwrap_or_else(|| panic!("{} is placed but not visible", tile.id));
                    if tiles.len() > 1 {
                        assert!(
                            source.pin.is_none(),
                            "{} carries its own pin in a shared block at {win_w}x{win_h}",
                            tile.id
                        );
                    }
                    if source.pin.is_none() {
                        assert_close(tile.w, source.rect.w * unit, PIXEL_EPS, "width in a block");
                        assert_close(tile.h, source.rect.h * unit, PIXEL_EPS, "height in a block");
                    }
                    for other in tiles.iter().skip(index + 1) {
                        let other_source = sources
                            .get(other.id.as_str())
                            .unwrap_or_else(|| panic!("{} is placed but not visible", other.id));
                        assert_close(
                            tile.x - other.x,
                            (source.rect.x - other_source.rect.x) * unit,
                            PIXEL_EPS,
                            "x distance in a block",
                        );
                        assert_close(
                            tile.y - other.y,
                            (source.rect.y - other_source.rect.y) * unit,
                            PIXEL_EPS,
                            "y distance in a block",
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn own_pin_leaves_the_block() {
    let base = || Layout {
        hero_index: 0,
        tiles: vec![
            tile("pinned", [4.0, 4.0, 20.0, 12.0]),
            tile("near", [26.0, 4.0, 20.0, 12.0]),
            tile("next", [48.0, 4.0, 20.0, 12.0]),
            tile("lonely", [90.0, 40.0, 20.0, 12.0]),
        ],
    };

    let mut layout = base();
    layout.tiles[0].pin = Some(Pin {
        x: PinX::Right,
        y: PinY::Bottom,
    });
    let solved = solve(&layout, LayoutKind::Landscape, 3200.0, 900.0);
    let pinned = find(&solved, "pinned");
    let near = find(&solved, "near");
    let next = find(&solved, "next");
    let lonely = find(&solved, "lonely");
    assert_ne!(pinned.block, near.block);
    assert_eq!(near.block, next.block, "the unpinned neighbours still move together");
    assert_ne!(near.block, lonely.block);
    assert_eq!(solved.tiles.len(), 4);
    // u = 10, extra_x = 1600, extra_y = 0.
    assert_close(pinned.x, 4.0 * 10.0 + 1600.0, PIXEL_EPS, "right pin x");
    assert_close(pinned.y, 4.0 * 10.0, PIXEL_EPS, "bottom pin y without slack");
    assert_close(pinned.w, 20.0 * 10.0, PIXEL_EPS, "pinned width");
    assert_close(pinned.h, 12.0 * 10.0, PIXEL_EPS, "pinned height");
    assert_close(near.x, 26.0 * 10.0, PIXEL_EPS, "near x");
    assert_close(next.x, 48.0 * 10.0, PIXEL_EPS, "next x");

    let mut layout = base();
    layout.tiles[0].pin = Some(Pin {
        x: PinX::Left,
        y: PinY::Bottom,
    });
    let solved = solve(&layout, LayoutKind::Landscape, 1600.0, 1350.0);
    // u = 10, extra_x = 0, extra_y = 450.
    let pinned = find(&solved, "pinned");
    assert_close(pinned.x, 4.0 * 10.0, PIXEL_EPS, "left pin x");
    assert_close(pinned.y, 4.0 * 10.0 + 450.0, PIXEL_EPS, "bottom pin y");
    assert_close(pinned.w, 20.0 * 10.0, PIXEL_EPS, "pinned width");
    assert_close(pinned.h, 12.0 * 10.0, PIXEL_EPS, "pinned height");

    let mut layout = base();
    layout.tiles[0].pin = Some(Pin {
        x: PinX::Center,
        y: PinY::Middle,
    });
    let solved = solve(&layout, LayoutKind::Landscape, 3200.0, 900.0);
    // u = 10, extra_x = 1600, extra_y = 0.
    let pinned = find(&solved, "pinned");
    assert_close(pinned.x, 4.0 * 10.0 + 800.0, PIXEL_EPS, "centre pin x");
    assert_close(pinned.y, 4.0 * 10.0, PIXEL_EPS, "middle pin y without slack");
    let solved = solve(&layout, LayoutKind::Landscape, 1600.0, 1350.0);
    // u = 10, extra_x = 0, extra_y = 450.
    let pinned = find(&solved, "pinned");
    assert_close(pinned.x, 4.0 * 10.0, PIXEL_EPS, "centre pin x without slack");
    assert_close(pinned.y, 4.0 * 10.0 + 225.0, PIXEL_EPS, "middle pin y");

    // A pinned tile between two loose ones does not tie them together.
    let mut bridge = tile("bridge", [11.0, 20.0, 10.0, 10.0]);
    bridge.pin = Some(Pin {
        x: PinX::Right,
        y: PinY::Top,
    });
    let layout = Layout {
        hero_index: 0,
        tiles: vec![
            tile("left", [0.0, 20.0, 10.0, 10.0]),
            bridge,
            tile("right", [22.0, 20.0, 10.0, 10.0]),
        ],
    };
    let solved = solve(&layout, LayoutKind::Landscape, 1920.0, 1080.0);
    let left = find(&solved, "left");
    let bridge = find(&solved, "bridge");
    let right = find(&solved, "right");
    assert_ne!(left.block, bridge.block);
    assert_ne!(bridge.block, right.block);
    assert_ne!(left.block, right.block);
    assert_eq!(solved.tiles.len(), 3);
}

#[test]
fn stretch_grows() {
    let mut both = tile("both", [10.0, 10.0, 20.0, 10.0]);
    both.pin = Some(Pin {
        x: PinX::Stretch,
        y: PinY::Stretch,
    });
    let mut across = tile("across", [40.0, 10.0, 20.0, 10.0]);
    across.pin = Some(Pin {
        x: PinX::Stretch,
        y: PinY::Top,
    });
    let mut down = tile("down", [4.0, 40.0, 20.0, 10.0]);
    down.pin = Some(Pin {
        x: PinX::Left,
        y: PinY::Stretch,
    });
    let loose = tile("loose", [90.0, 40.0, 20.0, 10.0]);
    let layout = Layout {
        hero_index: 0,
        tiles: vec![both, across, down, loose],
    };

    // Wide window: u = 12, extra_x = 1280, extra_y = 0.
    let wide = solve(&layout, LayoutKind::Landscape, 3200.0, 1080.0);
    let unit = wide.unit;
    assert_close(unit, 12.0, PIXEL_EPS, "unit");
    let both_wide = find(&wide, "both");
    assert_close(both_wide.x, 10.0 * unit, PIXEL_EPS, "stretch stays at its left edge");
    assert_close(both_wide.y, 10.0 * unit, PIXEL_EPS, "stretch stays at its top edge");
    assert_close(both_wide.w, 20.0 * unit + 1280.0, PIXEL_EPS, "stretch width");
    assert_close(both_wide.h, 10.0 * unit, PIXEL_EPS, "stretch height without slack");
    let across_wide = find(&wide, "across");
    assert_close(across_wide.w, 20.0 * unit + 1280.0, PIXEL_EPS, "across grows");
    assert_close(across_wide.h, 10.0 * unit, PIXEL_EPS, "across keeps its height");
    let down_wide = find(&wide, "down");
    assert_close(down_wide.w, 20.0 * unit, PIXEL_EPS, "down keeps its width");
    assert_close(down_wide.h, 10.0 * unit, PIXEL_EPS, "down keeps its height");
    let loose_wide = find(&wide, "loose");
    assert_close(loose_wide.w, 20.0 * unit, PIXEL_EPS, "loose keeps its width");
    assert_close(loose_wide.h, 10.0 * unit, PIXEL_EPS, "loose keeps its height");

    let wider = solve(&layout, LayoutKind::Landscape, 3201.0, 1080.0);
    assert_close(
        find(&wider, "both").w,
        both_wide.w + 1.0,
        PIXEL_EPS,
        "one more pixel wide",
    );
    assert_close(find(&wider, "both").x, both_wide.x, PIXEL_EPS, "stretch x stays put");
    assert_close(
        find(&wider, "loose").w,
        loose_wide.w,
        PIXEL_EPS,
        "loose width stays put",
    );

    // Tall window: u = 8, extra_x = 0, extra_y = 630.
    let tall = solve(&layout, LayoutKind::Landscape, 1280.0, 1350.0);
    let unit = tall.unit;
    assert_close(unit, 8.0, PIXEL_EPS, "unit");
    let both_tall = find(&tall, "both");
    assert_close(both_tall.x, 10.0 * unit, PIXEL_EPS, "stretch stays at its left edge");
    assert_close(both_tall.y, 10.0 * unit, PIXEL_EPS, "stretch stays at its top edge");
    assert_close(both_tall.w, 20.0 * unit, PIXEL_EPS, "stretch width without slack");
    assert_close(both_tall.h, 10.0 * unit + 630.0, PIXEL_EPS, "stretch height");
    let across_tall = find(&tall, "across");
    assert_close(across_tall.w, 20.0 * unit, PIXEL_EPS, "across keeps its width");
    assert_close(across_tall.h, 10.0 * unit, PIXEL_EPS, "across keeps its height");
    let down_tall = find(&tall, "down");
    assert_close(down_tall.w, 20.0 * unit, PIXEL_EPS, "down keeps its width");
    assert_close(down_tall.h, 10.0 * unit + 630.0, PIXEL_EPS, "down grows");
    let loose_tall = find(&tall, "loose");
    assert_close(loose_tall.w, 20.0 * unit, PIXEL_EPS, "loose keeps its width");
    assert_close(loose_tall.h, 10.0 * unit, PIXEL_EPS, "loose keeps its height");

    let taller = solve(&layout, LayoutKind::Landscape, 1280.0, 1351.0);
    assert_close(
        find(&taller, "both").h,
        both_tall.h + 1.0,
        PIXEL_EPS,
        "one more pixel tall",
    );
    assert_close(find(&taller, "both").y, both_tall.y, PIXEL_EPS, "stretch y stays put");
    assert_close(
        find(&taller, "loose").h,
        loose_tall.h,
        PIXEL_EPS,
        "loose height stays put",
    );
}

#[test]
fn to_canvas_inverts_solve() {
    let doc = signal_lobby();
    let golden = golden();
    let mut rng = Rng::new(0x70CA_0A55);
    let mut windows: Vec<(f32, f32)> = golden.cases.iter().map(|case| (case.size[0], case.size[1])).collect();
    windows.extend(random_windows(&mut rng, 24));

    for (win_w, win_h) in windows {
        let kind = orientation(win_w, win_h);
        let mut layouts = vec![layout_for(&doc, kind).clone()];
        for _ in 0..4 {
            let count = 2 + rng.below(16);
            layouts.push(random_layout(&mut rng, kind, count));
        }
        for layout in &layouts {
            let solved = solve(layout, kind, win_w, win_h);
            let sources = visible_tiles(layout);
            for placed in &solved.tiles {
                let source = sources
                    .get(placed.id.as_str())
                    .unwrap_or_else(|| panic!("{} is placed but not visible", placed.id));
                let origin = to_canvas(&solved, placed.block, placed.x, placed.y);
                assert_close(origin.x, source.rect.x, UNIT_EPS, "origin x back in units");
                assert_close(origin.y, source.rect.y, UNIT_EPS, "origin y back in units");
                let stretched_x = matches!(source.pin, Some(Pin { x: PinX::Stretch, .. }));
                let stretched_y = matches!(source.pin, Some(Pin { y: PinY::Stretch, .. }));
                if !stretched_x {
                    let right = to_canvas(&solved, placed.block, placed.x + placed.w, placed.y);
                    assert_close(
                        right.x,
                        source.rect.x + source.rect.w,
                        UNIT_EPS,
                        "right edge back in units",
                    );
                }
                if !stretched_y {
                    let bottom = to_canvas(&solved, placed.block, placed.x, placed.y + placed.h);
                    assert_close(
                        bottom.y,
                        source.rect.y + source.rect.h,
                        UNIT_EPS,
                        "bottom edge back in units",
                    );
                }
                if !stretched_x && !stretched_y {
                    let center = to_canvas(
                        &solved,
                        placed.block,
                        placed.x + placed.w / 2.0,
                        placed.y + placed.h / 2.0,
                    );
                    assert_close(
                        center.x,
                        source.rect.x + source.rect.w / 2.0,
                        UNIT_EPS,
                        "centre x back in units",
                    );
                    assert_close(
                        center.y,
                        source.rect.y + source.rect.h / 2.0,
                        UNIT_EPS,
                        "centre y back in units",
                    );
                }
            }
        }
    }
}

#[test]
fn resizing_is_steady() {
    let doc = signal_lobby();
    let golden = golden();
    let mut rng = Rng::new(0x5EAD_7E57);
    let mut windows: Vec<(f32, f32)> = golden.cases.iter().map(|case| (case.size[0], case.size[1])).collect();
    windows.extend(random_windows(&mut rng, 32));
    windows.extend([
        (700.0, 700.0),
        (700.0, 699.0),
        (700.0, 701.0),
        (568.0, 568.0),
        (1440.0, 1440.0),
        (1000.5, 700.5),
        (559.25, 912.75),
    ]);

    for (win_w, win_h) in windows {
        let kind = orientation(win_w, win_h);
        let mut layouts = vec![layout_for(&doc, kind).clone()];
        for _ in 0..3 {
            let count = 2 + rng.below(14);
            layouts.push(random_layout(&mut rng, kind, count));
        }
        for layout in &layouts {
            let base = solve(layout, kind, win_w, win_h);
            for (nw, nh) in [
                (win_w + 1.0, win_h),
                (win_w - 1.0, win_h),
                (win_w, win_h + 1.0),
                (win_w, win_h - 1.0),
            ] {
                if orientation(nw, nh) != kind {
                    continue;
                }
                let moved = solve(layout, kind, nw, nh);
                assert_eq!(moved.tiles.len(), base.tiles.len());
                for tile in &base.tiles {
                    let next = find(&moved, &tile.id);
                    assert_eq!(next.block, tile.block, "{} stays in its block", tile.id);
                    let dx = (next.x - tile.x).abs();
                    let dy = (next.y - tile.y).abs();
                    let dw = (next.w - tile.w).abs();
                    let dh = (next.h - tile.h).abs();
                    assert!(
                        dx <= 2.0 + PIXEL_EPS,
                        "{} moved {dx} px in x from {win_w}x{win_h} to {nw}x{nh}",
                        tile.id
                    );
                    assert!(
                        dy <= 2.0 + PIXEL_EPS,
                        "{} moved {dy} px in y from {win_w}x{win_h} to {nw}x{nh}",
                        tile.id
                    );
                    assert!(
                        dw <= 2.0 + PIXEL_EPS,
                        "{} grew {dw} px in width from {win_w}x{win_h} to {nw}x{nh}",
                        tile.id
                    );
                    assert!(
                        dh <= 2.0 + PIXEL_EPS,
                        "{} grew {dh} px in height from {win_w}x{win_h} to {nw}x{nh}",
                        tile.id
                    );
                }
            }
        }
    }
}
