//! Changing a lobby document: edits, undo, snapping and free spots.
#![cfg(test)]

use au_contracts::home::{
    Accent, Action, ArtRef, Corner, EditError, EditOp, FontRef, Hero, HomeDoc, Idle, Layout, LayoutKind, Layouts,
    Motion, Paint, Point, Rect, Scene, Size, SkinRef, Stop, Stroke, Tile, TileActions, TileMove, TileStyle, Variant,
};
use au_home::doc::validate;
use au_home::edit::{Guide, History, apply, place_free, snap};
use serde_json::json;

const EPS: f32 = 0.001;

fn tile(id: &str, [x, y, w, h]: [f32; 4]) -> Tile {
    Tile {
        id: id.to_string(),
        widget: "clock".to_string(),
        rect: Rect { x, y, w, h },
        pin: None,
        style: TileStyle::default(),
        config: json!({}),
        actions: TileActions::default(),
        hidden: false,
        locked: false,
    }
}

fn layout(tiles: Vec<Tile>) -> Layout {
    Layout { tiles, hero_index: 0 }
}

fn doc_with_landscape(tiles: Vec<Tile>) -> HomeDoc {
    HomeDoc {
        layouts: Layouts {
            landscape: Layout { tiles, hero_index: 0 },
            ..Layouts::default()
        },
        ..HomeDoc::default()
    }
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= EPS,
        "{what}: got {actual}, expected {expected}"
    );
}

fn assert_rect_close(actual: Rect, expected: [f32; 4], what: &str) {
    assert_close(actual.x, expected[0], &format!("{what} x"));
    assert_close(actual.y, expected[1], &format!("{what} y"));
    assert_close(actual.w, expected[2], &format!("{what} w"));
    assert_close(actual.h, expected[3], &format!("{what} h"));
}

fn has_vertical(guides: &[Guide], at: f32) -> bool {
    guides
        .iter()
        .any(|guide| matches!(guide, Guide::Vertical(x) if (*x - at).abs() <= 1e-4))
}

fn has_horizontal(guides: &[Guide], at: f32) -> bool {
    guides
        .iter()
        .any(|guide| matches!(guide, Guide::Horizontal(y) if (*y - at).abs() <= 1e-4))
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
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

fn random_kind(rng: &mut Rng) -> LayoutKind {
    if rng.chance(50) {
        LayoutKind::Portrait
    } else {
        LayoutKind::Landscape
    }
}

fn random_rect(rng: &mut Rng) -> Rect {
    let x = rng.between(-20.0, 180.0);
    let y = rng.between(-20.0, 180.0);
    let w = rng.between(-5.0, 90.0);
    let h = rng.between(-5.0, 80.0);
    Rect { x, y, w, h }
}

fn random_tile(id: String, rng: &mut Rng) -> Tile {
    let rect = random_rect(rng);
    let hidden = rng.chance(15);
    let locked = rng.chance(15);
    let opacity = rng.between(-0.5, 1.5);
    let text_scale = rng.between(0.0, 4.0);
    let corner_size = rng.between(-5.0, 25.0);
    let pad = rng.between(-2.0, 12.0);
    let style = TileStyle {
        opacity: Some(opacity),
        text_scale: Some(text_scale),
        corner_size: Some(corner_size),
        pad: Some(pad),
        ..TileStyle::default()
    };
    let tap = if rng.chance(30) {
        Some(if rng.chance(50) {
            Action::new("app.open")
        } else {
            Action::new("future.action")
        })
    } else {
        None
    };
    let actions = TileActions {
        tap,
        ..TileActions::default()
    };
    Tile {
        id,
        widget: "clock".to_string(),
        rect,
        pin: None,
        style,
        config: json!({ "seed": true }),
        actions,
        hidden,
        locked,
    }
}

fn random_id(rng: &mut Rng, layout: &Layout, step: usize) -> String {
    if !layout.tiles.is_empty() && rng.chance(75) {
        let index = rng.below(layout.tiles.len());
        layout.tiles[index].id.clone()
    } else {
        format!("missing-{step}")
    }
}

fn random_op(rng: &mut Rng, doc: &HomeDoc, step: usize) -> EditOp {
    let kind = random_kind(rng);
    let current = match kind {
        LayoutKind::Portrait => &doc.layouts.portrait,
        _ => &doc.layouts.landscape,
    };
    match rng.below(10) {
        0 => {
            let count = rng.below(3);
            let mut moves = Vec::with_capacity(count);
            for _ in 0..count {
                let id = random_id(rng, current, step);
                let rect = random_rect(rng);
                moves.push(TileMove { id, rect });
            }
            EditOp::MoveTiles {
                layout: kind,
                tiles: moves,
            }
        }
        1 => {
            let id = if rng.chance(80) {
                format!("new-{step}")
            } else {
                random_id(rng, current, step)
            };
            let tile = random_tile(id, rng);
            EditOp::AddTile { layout: kind, tile }
        }
        2 => {
            let count = rng.below(3);
            let mut ids = Vec::with_capacity(count);
            for _ in 0..count {
                ids.push(random_id(rng, current, step));
            }
            EditOp::RemoveTiles {
                layout: kind,
                tiles: ids,
            }
        }
        3 => {
            let id = random_id(rng, current, step);
            let tile = random_tile(id, rng);
            EditOp::SetTile { layout: kind, tile }
        }
        4 => {
            let id = random_id(rng, current, step);
            let to = rng.below(current.tiles.len() + 3) as u32;
            EditOp::Reorder {
                layout: kind,
                tile: id,
                to,
            }
        }
        5 => {
            let x = rng.between(-0.4, 1.4);
            let y = rng.between(-0.4, 1.4);
            let parallax = rng.between(-0.1, 0.3);
            let scene = Scene {
                focal: Point { x, y },
                parallax,
                ..Scene::default()
            };
            EditOp::SetScene { scene }
        }
        6 => {
            let hero = if rng.chance(70) {
                let x = rng.between(-0.4, 1.4);
                let y = rng.between(-0.4, 1.4);
                let height = rng.between(0.5, 1.5);
                let flip = rng.chance(50);
                let parallax = rng.between(-0.1, 0.2);
                Some(Hero {
                    art: ArtRef::Builtin {
                        id: "muse-01".to_string(),
                    },
                    anchor: Point { x, y },
                    height,
                    flip,
                    parallax,
                    idle: Idle::Still,
                    reactions: Vec::new(),
                })
            } else {
                None
            };
            EditOp::SetHero { hero }
        }
        7 => {
            let index = rng.below(4);
            EditOp::SetSkin {
                skin: SkinRef {
                    id: format!("skin-{index}"),
                    accent: Accent::Auto,
                },
            }
        }
        8 => {
            let pointer = rng.between(0.0, 1.5);
            let gyro = rng.between(0.0, 1.5);
            let beat = rng.between(0.0, 1.5);
            let idle = rng.between(0.0, 1.5);
            let motion = Motion {
                pointer,
                gyro,
                beat,
                idle,
            };
            EditOp::SetMotion { motion }
        }
        _ => EditOp::ResetLayout { layout: kind },
    }
}

#[test]
fn every_op_then_undo_is_identical() {
    let mut rng = Rng::new(0xE0E0_E020_2600);
    let mut initial = HomeDoc {
        id: "random-lobby".to_string(),
        ..HomeDoc::default()
    };
    for index in 0..6 {
        let tile = random_tile(format!("l{index}"), &mut rng);
        initial.layouts.landscape.tiles.push(tile);
    }
    for index in 0..4 {
        let tile = random_tile(format!("p{index}"), &mut rng);
        initial.layouts.portrait.tiles.push(tile);
    }
    let initial = validate(&initial).doc;
    let mut history = History::new(initial);

    for step in 0..2000 {
        let before = serde_json::to_string(history.current()).expect("a document writes");
        let op = random_op(&mut rng, history.current(), step);
        match apply(history.current(), &op) {
            Ok(next) => {
                let after = serde_json::to_string(&next).expect("a document writes");
                history.push(next);
                assert_eq!(
                    serde_json::to_string(history.current()).expect("a document writes"),
                    after,
                    "push keeps the new document at step {step}"
                );
                let undone = history.undo().expect("the pushed change can be undone");
                assert_eq!(
                    serde_json::to_string(undone).expect("a document writes"),
                    before,
                    "undo gives back the exact document at step {step} with {op:?}"
                );
                let redone = history.redo().expect("the undone change can be redone");
                assert_eq!(
                    serde_json::to_string(redone).expect("a document writes"),
                    after,
                    "redo gives the new document at step {step}"
                );
            }
            Err(error) => {
                assert_eq!(
                    serde_json::to_string(history.current()).expect("a document writes"),
                    before,
                    "a refused edit changes nothing at step {step}: {error:?}"
                );
            }
        }
    }
}

#[test]
fn drag_is_one_undo_step() {
    let doc = doc_with_landscape(vec![
        tile("a", [10.0, 10.0, 20.0, 10.0]),
        tile("b", [40.0, 10.0, 20.0, 10.0]),
        tile("c", [70.0, 10.0, 20.0, 10.0]),
    ]);
    let mut history = History::new(doc);
    let start = serde_json::to_string(history.current()).expect("a document writes");

    history.begin_drag();
    for (index, id) in ["a", "b", "c"].iter().enumerate() {
        let op = EditOp::MoveTiles {
            layout: LayoutKind::Landscape,
            tiles: vec![TileMove {
                id: (*id).to_string(),
                rect: Rect {
                    x: 10.0 + index as f32 * 22.0,
                    y: 30.0,
                    w: 20.0,
                    h: 10.0,
                },
            }],
        };
        let moved = apply(history.current(), &op).expect("the tile moves");
        history.push(moved);
    }
    let several = EditOp::MoveTiles {
        layout: LayoutKind::Landscape,
        tiles: vec![
            TileMove {
                id: "a".to_string(),
                rect: Rect {
                    x: 12.0,
                    y: 32.0,
                    w: 20.0,
                    h: 10.0,
                },
            },
            TileMove {
                id: "b".to_string(),
                rect: Rect {
                    x: 36.0,
                    y: 32.0,
                    w: 20.0,
                    h: 10.0,
                },
            },
            TileMove {
                id: "c".to_string(),
                rect: Rect {
                    x: 60.0,
                    y: 32.0,
                    w: 20.0,
                    h: 10.0,
                },
            },
        ],
    };
    let moved = apply(history.current(), &several).expect("several tiles move together");
    history.push(moved);
    history.end_drag();
    let end = serde_json::to_string(history.current()).expect("a document writes");
    assert_ne!(start, end);
    assert_eq!(
        serde_json::to_string(history.undo().expect("one undo step")).expect("a document writes"),
        start,
        "the whole drag is one undo step"
    );
    assert_eq!(
        serde_json::to_string(history.redo().expect("one redo step")).expect("a document writes"),
        end,
        "redo restores the whole drag"
    );

    history.begin_drag();
    let again = apply(
        history.current(),
        &EditOp::MoveTiles {
            layout: LayoutKind::Landscape,
            tiles: vec![TileMove {
                id: "a".to_string(),
                rect: Rect {
                    x: 4.0,
                    y: 4.0,
                    w: 20.0,
                    h: 10.0,
                },
            }],
        },
    )
    .expect("a second drag moves");
    history.push(again);
    history.end_drag();
    let after_second = serde_json::to_string(history.current()).expect("a document writes");
    assert_eq!(
        serde_json::to_string(history.undo().expect("the second drag undoes")).expect("a document writes"),
        end
    );
    assert_eq!(
        serde_json::to_string(history.undo().expect("the first drag undoes")).expect("a document writes"),
        start
    );
    assert!(!history.can_undo());
    assert!(history.can_redo());
    assert_eq!(
        serde_json::to_string(history.redo().expect("redo the first drag")).expect("a document writes"),
        end
    );
    assert_eq!(
        serde_json::to_string(history.redo().expect("redo the second drag")).expect("a document writes"),
        after_second
    );
    assert!(!history.can_redo());
}

#[test]
fn history_keeps_100_documents() {
    let mut history = History::new(HomeDoc::default());
    for index in 0..130 {
        let mut next = history.current().clone();
        next.id = format!("v{index}");
        history.push(next);
    }
    let mut undone = 0;
    while history.undo().is_some() {
        undone += 1;
    }
    assert_eq!(undone, 100, "the last 100 documents can be undone");
    assert_eq!(history.current().id, "v29");
    assert!(!history.can_undo());
    let mut redone = 0;
    while history.redo().is_some() {
        redone += 1;
    }
    assert_eq!(redone, 100);
    assert_eq!(history.current().id, "v129");
    assert!(!history.can_redo());
}

#[test]
fn snap_to_grid_neighbours_and_equal_gaps() {
    let empty = layout(Vec::new());
    let grid_rect = Rect {
        x: 13.2,
        y: 16.6,
        w: 10.0,
        h: 8.0,
    };
    let (snapped, guides) = snap(&empty, &[], grid_rect, false);
    assert_rect_close(snapped, [13.0, 17.0, 10.0, 8.0], "grid snap");
    assert!(guides.is_empty(), "a grid snap needs no guide: {guides:?}");
    assert_eq!(snap(&empty, &[], grid_rect, false), (snapped, guides));
    assert_eq!(snap(&empty, &[], grid_rect, true), (grid_rect, Vec::new()));

    let off_grid = layout(vec![tile("n", [10.0, 10.0, 20.3, 10.0])]);
    let (snapped, guides) = snap(
        &off_grid,
        &[],
        Rect {
            x: 30.4,
            y: 50.0,
            w: 10.0,
            h: 8.0,
        },
        false,
    );
    assert_rect_close(snapped, [30.3, 50.0, 10.0, 8.0], "neighbour edge snap");
    assert!(has_vertical(&guides, 30.3), "an edge guide: {guides:?}");
    let (stays, _) = snap(&off_grid, &[], snapped, false);
    assert_rect_close(stays, [30.3, 50.0, 10.0, 8.0], "an already snapped tile does not jump");

    let (centered, guides) = snap(
        &off_grid,
        &[],
        Rect {
            x: 15.2,
            y: 50.0,
            w: 10.0,
            h: 8.0,
        },
        false,
    );
    assert_rect_close(centered, [15.15, 50.0, 10.0, 8.0], "centre snap");
    assert!(has_vertical(&guides, 20.15), "a centre guide: {guides:?}");

    let on_grid = layout(vec![tile("n", [10.0, 10.0, 20.0, 10.0])]);
    let (tied, guides) = snap(
        &on_grid,
        &[],
        Rect {
            x: 30.5,
            y: 60.0,
            w: 10.0,
            h: 8.0,
        },
        false,
    );
    assert_rect_close(tied, [30.0, 60.0, 10.0, 8.0], "tie goes to the neighbour");
    assert!(has_vertical(&guides, 30.0), "the tie guide: {guides:?}");

    let spaced = layout(vec![
        tile("left", [10.0, 20.0, 20.0, 10.0]),
        tile("right", [45.0, 20.0, 20.0, 10.0]),
    ]);
    let (even, guides) = snap(
        &spaced,
        &[],
        Rect {
            x: 32.55,
            y: 20.0,
            w: 10.0,
            h: 10.0,
        },
        false,
    );
    assert_rect_close(even, [32.5, 20.0, 10.0, 10.0], "equal gaps between neighbours");
    assert!(has_vertical(&guides, 32.5), "a gap guide: {guides:?}");

    let repeating = layout(vec![
        tile("first", [10.0, 50.0, 20.0, 10.0]),
        tile("second", [37.3, 50.0, 10.0, 10.0]),
    ]);
    let (repeated, guides) = snap(
        &repeating,
        &[],
        Rect {
            x: 54.35,
            y: 50.0,
            w: 10.0,
            h: 10.0,
        },
        false,
    );
    assert_rect_close(repeated, [54.6, 50.0, 10.0, 10.0], "repeated equal gap");
    assert!(has_vertical(&guides, 54.6), "a repeated gap guide: {guides:?}");

    let stacked = layout(vec![
        tile("top", [60.0, 10.0, 20.0, 10.0]),
        tile("bottom", [60.0, 45.0, 20.0, 10.0]),
    ]);
    let (vertical, guides) = snap(
        &stacked,
        &[],
        Rect {
            x: 60.0,
            y: 27.55,
            w: 20.0,
            h: 10.0,
        },
        false,
    );
    assert_rect_close(vertical, [60.0, 27.5, 20.0, 10.0], "equal gap vertically");
    assert!(has_horizontal(&guides, 27.5), "a horizontal gap guide: {guides:?}");

    let itself = layout(vec![
        tile("self", [10.0, 10.0, 20.3, 10.0]),
        Tile {
            hidden: true,
            ..tile("hidden", [10.0, 60.0, 20.3, 10.0])
        },
    ]);
    let (ignored, guides) = snap(
        &itself,
        &["self"],
        Rect {
            x: 30.4,
            y: 10.0,
            w: 10.0,
            h: 8.0,
        },
        false,
    );
    assert_rect_close(ignored, [30.0, 10.0, 10.0, 8.0], "ignored tiles do not snap it");
    assert!(guides.is_empty(), "no guides from ignored tiles: {guides:?}");
}

#[test]
fn place_free_avoids_existing_tiles() {
    let empty = layout(Vec::new());
    assert_eq!(place_free(&empty, Size { w: 10.0, h: 8.0 }), Point { x: 2.0, y: 2.0 });
    let busy = layout(vec![
        tile("a", [2.0, 2.0, 40.0, 20.0]),
        tile("b", [2.0, 22.0, 40.0, 20.0]),
        tile("c", [44.0, 2.0, 30.0, 20.0]),
    ]);
    let size = Size { w: 10.0, h: 8.0 };
    let spot = place_free(&busy, size);
    assert_eq!(place_free(&busy, size), spot, "the same spot every time");
    assert!(spot.x >= 0.0 && spot.y >= 0.0);
    let candidate = Rect {
        x: spot.x,
        y: spot.y,
        w: size.w,
        h: size.h,
    };
    for existing in &busy.tiles {
        assert!(
            !overlaps(existing.rect, candidate),
            "{} overlaps the new tile at {spot:?}",
            existing.id
        );
    }
}

#[test]
fn locked_tiles_do_not_move() {
    let mut locked = tile("locked", [10.0, 10.0, 20.0, 10.0]);
    locked.locked = true;
    let doc = doc_with_landscape(vec![locked, tile("free", [40.0, 10.0, 20.0, 10.0])]);
    let before = serde_json::to_string(&doc).expect("a document writes");
    let moved = apply(
        &doc,
        &EditOp::MoveTiles {
            layout: LayoutKind::Landscape,
            tiles: vec![
                TileMove {
                    id: "locked".to_string(),
                    rect: Rect {
                        x: 100.0,
                        y: 60.0,
                        w: 20.0,
                        h: 10.0,
                    },
                },
                TileMove {
                    id: "free".to_string(),
                    rect: Rect {
                        x: 50.0,
                        y: 20.0,
                        w: 20.0,
                        h: 10.0,
                    },
                },
            ],
        },
    )
    .expect("the unlocked tile moves");
    assert_eq!(
        moved.layouts.landscape.tiles[0].rect,
        Rect {
            x: 10.0,
            y: 10.0,
            w: 20.0,
            h: 10.0
        }
    );
    assert_eq!(
        moved.layouts.landscape.tiles[1].rect,
        Rect {
            x: 50.0,
            y: 20.0,
            w: 20.0,
            h: 10.0
        }
    );
    let unchanged = apply(
        &doc,
        &EditOp::MoveTiles {
            layout: LayoutKind::Landscape,
            tiles: vec![TileMove {
                id: "locked".to_string(),
                rect: Rect {
                    x: 100.0,
                    y: 60.0,
                    w: 20.0,
                    h: 10.0,
                },
            }],
        },
    )
    .expect("trying to move a locked tile is not an error");
    assert_eq!(serde_json::to_string(&unchanged).expect("a document writes"), before);
}

#[test]
fn too_many_tiles_is_refused() {
    let mut tiles = Vec::new();
    for index in 0..60 {
        let x = 2.0 + (index % 12) as f32 * 13.0;
        let y = 2.0 + (index / 12) as f32 * 10.0;
        tiles.push(tile(&format!("t{index}"), [x, y, 10.0, 8.0]));
    }
    let doc = doc_with_landscape(tiles);
    let before = serde_json::to_string(&doc).expect("a document writes");
    let extra = tile("extra", [2.0, 2.0, 10.0, 8.0]);
    assert_eq!(
        apply(
            &doc,
            &EditOp::AddTile {
                layout: LayoutKind::Landscape,
                tile: extra,
            }
        ),
        Err(EditError::TooManyTiles)
    );
    assert_eq!(serde_json::to_string(&doc).expect("a document writes"), before);

    let removed = apply(
        &doc,
        &EditOp::RemoveTiles {
            layout: LayoutKind::Landscape,
            tiles: vec!["t0".to_string()],
        },
    )
    .expect("a tile leaves");
    let duplicate = tile("t1", [2.0, 2.0, 10.0, 8.0]);
    assert_eq!(
        apply(
            &removed,
            &EditOp::AddTile {
                layout: LayoutKind::Landscape,
                tile: duplicate,
            }
        ),
        Err(EditError::DuplicateId)
    );
    assert_eq!(
        apply(
            &doc,
            &EditOp::RemoveTiles {
                layout: LayoutKind::Landscape,
                tiles: vec!["nope".to_string()],
            }
        ),
        Err(EditError::NoSuchTile)
    );
    assert_eq!(
        apply(
            &doc,
            &EditOp::SetTile {
                layout: LayoutKind::Landscape,
                tile: tile("nope", [2.0, 2.0, 10.0, 8.0]),
            }
        ),
        Err(EditError::NoSuchTile)
    );
    assert_eq!(
        apply(
            &doc,
            &EditOp::Reorder {
                layout: LayoutKind::Landscape,
                tile: "nope".to_string(),
                to: 0,
            }
        ),
        Err(EditError::NoSuchTile)
    );
    assert_eq!(
        apply(
            &doc,
            &EditOp::MoveTiles {
                layout: LayoutKind::Landscape,
                tiles: vec![TileMove {
                    id: "nope".to_string(),
                    rect: Rect {
                        x: 2.0,
                        y: 2.0,
                        w: 10.0,
                        h: 8.0,
                    },
                }],
            }
        ),
        Err(EditError::NoSuchTile)
    );
}

#[test]
fn style_overrides_survive_a_skin_change() {
    let style = TileStyle {
        variant: Variant::Banner,
        fill: Some(Paint::Linear {
            angle: 30.0,
            stops: vec![
                Stop {
                    at: 0.0,
                    color: "#112233".to_string(),
                },
                Stop {
                    at: 1.0,
                    color: "#445566".to_string(),
                },
            ],
        }),
        picture: Some(ArtRef::Builtin {
            id: "dawn-relay".to_string(),
        }),
        ink: Some("#ffffff".to_string()),
        accent: Some("#E9B44C".to_string()),
        border: Some(Stroke {
            color: "accent".to_string(),
            width: 1.5,
        }),
        corner: Some(Corner::Cut),
        corner_size: Some(4.0),
        shadow: Some(2.0),
        frosted: Some(true),
        opacity: Some(0.75),
        pad: Some(2.5),
        font: Some(FontRef {
            file: Some("fonts/x.ttf".to_string()),
            family: "X".to_string(),
            weight: 600,
        }),
        text_scale: Some(1.2),
        lean: Some([Point { x: 0.5, y: -1.0 }; 4]),
        mirror: Some(true),
    };

    let mut custom = tile("custom", [4.0, 4.0, 30.0, 14.0]);
    custom.style = style.clone();
    custom.config = json!({ "playlist": "late-night" });
    custom.actions.tap = Some(Action::new("app.open"));
    let doc = doc_with_landscape(vec![custom]);

    let changed = apply(
        &doc,
        &EditOp::SetSkin {
            skin: SkinRef {
                id: "user.ink".to_string(),
                accent: Accent::Auto,
            },
        },
    )
    .expect("the skin changes");
    assert_eq!(changed.skin.id, "user.ink");
    let tile = &changed.layouts.landscape.tiles[0];
    assert_eq!(tile.style, style, "every style override stays on the tile");
    assert_eq!(tile.config, json!({ "playlist": "late-night" }));
    assert_eq!(tile.actions.tap.as_ref().expect("the action stays").name, "app.open");
}
