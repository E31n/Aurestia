//! The scene shares its window coordinates with the editor, hit tests and the tile emblem.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

mod support;

use std::sync::Arc;

use au_contracts::engine::HomeSlice;
use au_contracts::home::{ArtProblem, ArtState, EffectKind, Fit, Layout, Point};
use au_contracts::theme::ThemeMode;
use au_ui_home::scene::{self, MotionState, Strings};
use au_ui_home::{Hit, StageArea};
use au_ui_kit::testing::draw;
use gpui_kit::{Bounds, Pixels, point, px, size};
use serde_json::json;
use support::{document, engine, fixture, page};

const SIZES: [(f32, f32); 5] = [(1920., 1080.), (3440., 1440.), (800., 800.), (360., 640.), (412., 915.)];

fn window(w: f32, h: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(37.), px(23.)),
        size: size(px(w), px(h)),
    }
}

fn ready(width: u32, height: u32) -> ArtState {
    ArtState::Ready {
        path: String::new(),
        width,
        height,
        moving: false,
        page: None,
    }
}

#[test]
fn hero_order_round_trips() {
    let old: Layout = serde_json::from_value(json!({})).expect("old layouts");
    assert_eq!(old.hero_index, 0);
    assert_eq!(serde_json::to_value(old).expect("default omitted"), json!({}));
    let mut doc = document();
    let layout = &mut doc.layouts.landscape;
    layout.tiles.truncate(3);
    layout.tiles[0].hidden = true;
    layout.hero_index = 2;
    let json = serde_json::to_value(&*layout).expect("layout");
    assert_eq!(json["heroIndex"], 2);
    assert_eq!(serde_json::from_value::<Layout>(json).expect("read"), *layout);
    let home = fixture(doc);
    let bounds = window(1280., 720.);
    let mut area = StageArea::new(&home, bounds);
    assert_eq!(area.hero_index, 1);
    let middle = bounds.center();
    let behind = area.tiles[0].id.clone();
    area.place(&behind, bounds);
    for touch in [true, false] {
        assert_eq!(area.hit(middle, touch), Some(Hit::Character));
    }
    let front = area.tiles[1].id.clone();
    area.place(&front, bounds);
    assert!(matches!(area.hit(middle, false), Some(Hit::Tile { id, .. }) if id == front));
}

#[test]
fn never_blank() {
    for state in [
        ArtState::Loading {
            fallback: "dawn-relay".into(),
        },
        ArtState::Fallback {
            id: "dawn-relay".into(),
            reason: ArtProblem::NotFound,
        },
        ArtState::Fallback {
            id: "dawn-relay".into(),
            reason: ArtProblem::Offline,
        },
    ] {
        let mut doc = document();
        doc.layouts = Default::default();
        doc.scene.effects.clear();
        let mut home = fixture(doc);
        home.scene = state.clone();
        home.hero = state;
        let picture = |slice| {
            draw(size(px(480.), px(270.)), ThemeMode::Dark, |window, cx| {
                page(au_ui_kit::home(), engine(slice), window, cx).1
            })
            .expect("render lobby")
        };
        let both = picture(home.clone());
        Arc::make_mut(&mut home.doc).hero = None;
        let sky = picture(home);
        assert!(sky.pixels().all(|p| p[3] == 255));
        assert!(sky.pixels().any(|p| p != sky.get_pixel(0, 0)));
        assert!(both == sky, "nobody stands there until the picture is here");
    }
}

#[test]
fn swap_is_a_crossfade() {
    assert_eq!(scene::FADE_MS, 240);
    assert_eq!(scene::fade(0, false), 0.);
    assert_eq!(scene::fade(120, false), 0.5);
    assert_eq!(scene::fade(240, false), 1.);
    assert_eq!(scene::fade(120, true), 1.);
    let mut last = 0.;
    for ms in 0..=300 {
        let alpha = scene::fade(ms, false);
        assert!((last..=1.).contains(&alpha));
        // The incoming opaque scene composites over a complete outgoing scene.
        assert_eq!(alpha + (1. - alpha), 1.);
        last = alpha;
    }
}

#[test]
fn cover_fit_and_focal_point() {
    for (w, h) in SIZES {
        for (iw, ih) in [(1, 1), (32, 4096), (8000, 32), (2300, 1100)] {
            let mut home = HomeSlice {
                scene: ready(iw, ih),
                ..HomeSlice::default()
            };
            for edge in [0., 0.13, 0.5, 1.] {
                let focal = Point { x: edge, y: 1. - edge };
                Arc::make_mut(&mut home.doc).scene.focal = focal;
                let area = StageArea::new(&home, window(w, h));
                let size = area.scene.size;
                assert!(size.width >= px(w - 0.01) && size.height >= px(h - 0.01));
                let offset = area.scene.origin - area.bounds.origin;
                assert!((offset.x + size.width * focal.x - px(w * focal.x)).abs() < px(0.1));
                assert!((offset.y + size.height * focal.y - px(h * focal.y)).abs() < px(0.1));
            }
            Arc::make_mut(&mut home.doc).scene.fit = Fit::Contain;
            let area = StageArea::new(&home, window(w, h));
            assert!(area.scene.size.width <= px(w + 0.01) && area.scene.size.height <= px(h + 0.01));
        }
    }
}

#[test]
fn pointer_moves_the_backdrop_but_keeps_the_character_and_tiles_fixed() {
    let mut home = fixture(document());
    home.scene = ready(1600, 900);
    for (w, h) in SIZES {
        let bounds = window(w, h);
        let still = StageArea::new(&home, bounds);
        for at in [bounds.origin, bounds.bottom_right()] {
            let mut moved = still.clone();
            scene::parallax(&mut moved, &home.doc, at);
            let far = (moved.scene.origin.x - still.scene.origin.x).abs();
            assert!(far > px(0.));
            assert_eq!(moved.character.expect("hero"), still.character.expect("hero"));
            assert_eq!(moved.tiles[0].bounds, still.tiles[0].bounds);
            assert!(moved.scene.origin.x <= bounds.origin.x && moved.scene.origin.y <= bounds.origin.y);
            assert!(moved.scene.right() >= bounds.right() && moved.scene.bottom() >= bounds.bottom());
        }
    }
}

#[test]
fn the_scene_glides_to_the_pointer_and_back() {
    let view = window(1600., 900.);
    let mut lean = scene::Lean::default();
    assert_eq!(lean.point(view), view.center(), "straight on before the mouse moves");
    assert!(lean.glide(view, Some(view.bottom_right()), 90_000));
    let first = lean.point(view).x - view.center().x;
    assert!(
        first > px(0.) && first < px(160.),
        "no jump at the first move: {first:?}"
    );
    let mut steps = 0;
    while lean.glide(view, Some(view.bottom_right()), 90_000 + steps * 16) {
        steps += 1;
        assert!(steps < 120, "it arrives");
    }
    assert_eq!(lean.point(view), view.bottom_right());
    assert!(lean.glide(view, None, 200_000), "back to the middle, also gliding");
    assert!(lean.point(view).x > px(1_300.));
}

#[test]
fn drag_and_zoom_keep_the_grabbed_pixel() {
    let mut home = fixture(document());
    home.scene = ready(1200, 900);
    Arc::make_mut(&mut home.doc).scene.scale = 2.;
    let bounds = window(960., 540.);
    let before = StageArea::new(&home, bounds);
    let start = bounds.center();
    let end = start + point(px(36.), px(-18.));
    let grabbed = scene::picture_point(before.scene, start, false).expect("inside");
    let next = scene::adjust_scene(&home.doc.scene, &before, start, end, 1.25);
    assert_eq!(next.scale, 2.5);
    Arc::make_mut(&mut home.doc).scene = next;
    let after = StageArea::new(&home, bounds);
    let released = scene::picture_point(after.scene, end, false).expect("inside");
    assert!((grabbed.x - released.x).abs() < 0.0001 && (grabbed.y - released.y).abs() < 0.0001);
    let hero = home.doc.hero.as_ref().expect("character");
    let mut placed = scene::adjust_hero(hero, &before, start, end, 0.8);
    assert_eq!(placed.height, hero.height * 0.8);
    placed.flip = true;
    Arc::make_mut(&mut home.doc).hero = Some(placed);
    let after = StageArea::new(&home, bounds);
    let grab = scene::picture_point(before.character.expect("before"), start, false).expect("inside");
    let release = scene::picture_point(after.character.expect("after"), end, true).expect("inside");
    assert!((1. - grab.x - release.x).abs() < 0.0001 && (grab.y - release.y).abs() < 0.0001);
}

#[test]
fn effects_rest_when_paused() {
    use EffectKind::*;
    let kinds = [
        Embers, Snow, Rain, Petals, Dust, Sparks, Shards, Scanlines, Grain, Strings,
    ];
    let live = MotionState::new(true, false, true, 1.);
    for kind in kinds {
        assert!(live.active(kind));
        for state in [
            MotionState::new(false, false, true, 1.),
            MotionState::new(true, true, true, 1.),
            MotionState::new(true, false, false, 1.),
        ] {
            assert!(!state.active(kind));
        }
    }
    let effects: Vec<_> = kinds
        .into_iter()
        .cycle()
        .take(100)
        .map(|effect| au_contracts::home::Effect { effect, amount: 100. })
        .collect();
    let counts = scene::sprite_counts(&effects);
    assert!(counts.iter().sum::<usize>() + 5 <= 120);
    assert!(counts[..9].iter().all(|count| *count > 0));
}

#[test]
fn strings_follow_and_can_be_plucked() {
    let home = fixture(document());
    for (w, h) in SIZES {
        let area = StageArea::new(&home, window(w, h));
        let tile = area.tiles.iter().find(|p| p.id == "np").expect("now playing");
        let end = scene::emblem_center(tile.bounds, px(8.), true);
        assert!(tile.bounds.contains(&end));
        assert!(end.x > tile.bounds.center().x);
        let strings = Strings::new(area.bounds, end);
        assert_eq!(strings.lines.len(), 5);
        for (band, line) in strings.lines.iter().enumerate() {
            assert_eq!(line.start.x, area.bounds.origin.x);
            assert_eq!(line.end, end);
            let middle = line.middle();
            let delta = point(px(0.), px(2.));
            assert!(strings.crossed(middle - delta, middle + delta)[band]);
            assert!(!strings.crossed(middle - delta, middle - delta)[band]);
            assert_eq!(line.amplitude(0., None), 0.);
            assert!(line.amplitude(0.6, Some(50)) > line.amplitude(0.6, None));
            assert_eq!(line.amplitude(0., Some(1000)), 0.);
        }
    }
}

#[test]
fn cover_is_blurred_and_tinted_and_a_flipped_hero_keeps_alpha() {
    use au_contracts::engine::{CoverData, PlaybackSlice, Query, QueryResult};
    use au_contracts::home::ArtRef;
    use au_contracts::ids::{ArtistId, CoverId, TrackId};
    use au_contracts::model::{ArtistRef, Track};
    use image::{ExtendedColorType, ImageEncoder as _, Rgba, RgbaImage, codecs::png::PngEncoder};

    let art = RgbaImage::from_fn(128, 128, |x, _| {
        if x < 64 {
            Rgba([255, 0, 0, 255])
        } else {
            Rgba([0, 0, 255, 0])
        }
    });
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(art.as_raw(), 128, 128, ExtendedColorType::Rgba8)
        .expect("test art");
    let cover = CoverId(7);
    let track = Track {
        id: TrackId(2),
        title: "Example".into(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: "Artist".into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: vec![],
        duration_ms: 1000,
        cover: Some(cover),
        versions: vec![],
        state: Default::default(),
        trim: Default::default(),
        bpm: None,
        key: None,
    };
    let picture = |doc| {
        let fake = engine(fixture(doc));
        fake.set_playback(PlaybackSlice {
            track: Some(track.clone()),
            ..PlaybackSlice::default()
        });
        fake.answer(
            Query::Cover { id: cover, px: 512 },
            QueryResult::Cover(CoverData::Bytes(bytes.clone())),
        );
        draw(size(px(256.), px(256.)), ThemeMode::Dark, |window, cx| {
            page(au_ui_kit::home(), fake, window, cx).1
        })
        .expect("cover")
    };
    let mut doc = document();
    doc.layouts = Default::default();
    doc.scene.effects.clear();
    doc.scene.dim = 0.;
    let mut hero = doc.hero.take().expect("hero");
    hero.art = ArtRef::Cover;
    hero.height = 1.;
    hero.anchor.x = 0.5;
    hero.flip = true;
    let sky = picture(doc.clone());
    doc.hero = Some(hero);
    let flipped = picture(doc.clone());
    assert_eq!(flipped.get_pixel(64, 128), sky.get_pixel(64, 128));
    assert!(flipped.get_pixel(192, 128)[0] > 245);
    doc.hero = None;
    doc.scene.art = ArtRef::Cover;
    let soft = picture(doc);
    let red = |x| soft.get_pixel(x, 128)[0];
    assert!(red(32) < 255 && red(32) > red(128) && red(128) > red(224));
    assert!(red(126).abs_diff(red(130)) < 35);
}
