#![cfg(test)]

use std::sync::Arc;

use au_contracts::home::{ArtState, LayoutKind, TileStyle};
use au_contracts::theme::ThemeMode;
use au_home::layout::{orientation, solve};
use au_ui_kit::testing::{draw, shot};
use gpui_kit::{
    AppContext as _, Context, IntoElement, Render, Styled, Window, div, linear_color_stop, linear_gradient, px, size,
};
use serde_json::json;

use super::support::{document, engine, fixture, page};

#[test]
fn rects_match_layout() {
    let mut doc = document();
    // Keep the backdrop flat so the edge samples measure tile geometry
    // independently of the contrast and detail of the packaged picture.
    doc.scene.dim = 1.;
    doc.scene.effects.clear();
    for layout in [&mut doc.layouts.landscape, &mut doc.layouts.portrait] {
        for tile in &mut layout.tiles {
            tile.style = serde_json::from_value(json!({"fill":"accent", "corner":"square", "shadow":0})).expect("flat");
        }
    }
    let mut slice = fixture(doc);
    let skin = Arc::make_mut(&mut slice.skin);
    skin.ornaments.clear();
    skin.emblems.clear();
    for (w, h) in [
        (1920., 1080.),
        (2560., 1080.),
        (1280., 960.),
        (412., 915.),
        (800., 800.),
    ] {
        let kind = orientation(w, h);
        let layout = if kind == LayoutKind::Portrait {
            &slice.doc.layouts.portrait
        } else {
            &slice.doc.layouts.landscape
        };
        let solved = solve(layout, kind, w, h);
        let image = draw(size(px(w), px(h)), ThemeMode::Dark, |window, cx| {
            page(au_ui_kit::home(), engine(slice.clone()), window, cx).1
        })
        .expect("picture");
        // A tile is distinguished from the dark background by its flat colour.
        let apart = |a: (u32, u32), b: (u32, u32)| {
            let (a, b) = (image.get_pixel(a.0, a.1).0, image.get_pixel(b.0, b.1).0);
            (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0)
        };
        for tile in &solved.tiles {
            // One pixel of rounding is allowed at each edge. Sample inside and in each adjoining gap.
            let left = tile.x.round() as u32;
            let top = tile.y.round() as u32;
            let right = (tile.x + tile.w).round() as u32;
            let bottom = (tile.y + tile.h).round() as u32;
            let inside = (left + 2, top + 2);
            assert!(apart(inside, (right - 3, bottom - 3)) <= 2, "{w}x{h} {tile:?}");
            for (x, y) in [
                (left - 2, top + 2),
                (left + 2, top - 2),
                (right + 1, bottom - 3),
                (right - 3, bottom + 1),
            ] {
                assert!(apart(inside, (x, y)) >= 40, "{w}x{h} {tile:?} at {x}, {y}");
            }
        }
    }
}

#[test]
fn every_style_field_changes_the_picture() {
    let picture = |style: TileStyle| {
        let mut doc = super::pair();
        doc.layouts.landscape.tiles.remove(0);
        let tile = &mut doc.layouts.landscape.tiles[0];
        tile.style = style;
        tile.rect.w = 76.;
        tile.rect.h = 36.;
        let mut slice = fixture(doc);
        let skin = Arc::make_mut(&mut slice.skin);
        let emblem = json!({"layers":[{"path":"M10 10H90V90H10Z","color":"accent"}]});
        skin.emblems
            .insert("queues".into(), serde_json::from_value(emblem).expect("emblem"));
        skin.icon.watermark = 0.2;
        let look = skin.looks.get_mut(&au_contracts::home::Variant::Tile).expect("tile");
        look.corner_size = 3.;
        look.corner = au_contracts::home::Corner::Round;
        look.frosted = false;
        look.fill = au_contracts::home::Paint::Solid("accentSoft".into());
        draw(size(px(640.), px(360.)), ThemeMode::Dark, |window, cx| {
            page(au_ui_kit::home(), engine(slice), window, cx).1
        })
        .expect("tile picture")
    };
    let base = picture(TileStyle::default());
    assert_eq!(base, picture(serde_json::from_value(json!({})).expect("no overrides")));
    for delta in [
        json!({"variant":"banner"}),
        json!({"fill":"positive"}),
        json!({"picture":{"kind":"cover"}}),
        json!({"ink":"warning"}),
        json!({"accent":"danger"}),
        json!({"border":{"color":"danger","width":1}}),
        json!({"corner":"cut"}),
        json!({"cornerSize":6}),
        json!({"shadow":3}),
        json!({"frosted":true}),
        json!({"opacity":0.3}),
        json!({"pad":3}),
        // Not the weight of the font: these pictures draw every text in one weight, unlike the app.
        json!({"textScale":2}),
    ] {
        let changed = picture(serde_json::from_value(delta.clone()).expect("one override"));
        assert!(base != changed, "no effect from {delta}");
    }
}

struct TestArt;

impl Render for TestArt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = au_ui_kit::Tokens::get(cx);
        div().size_full().bg(linear_gradient(
            135.,
            linear_color_stop(t.accent, 0.),
            linear_color_stop(t.background, 1.),
        ))
    }
}

#[test]
fn default_lobby() {
    struct Generated(std::path::PathBuf);
    impl Drop for Generated {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join(format!("generated-stage-{}.png", std::process::id()));
    let image = draw(size(px(64.), px(96.)), ThemeMode::Dark, |_, cx| {
        cx.new(|_| TestArt).into()
    })
    .expect("generated art");
    image.save(&path).expect("write generated art");
    let _cleanup = Generated(path.clone());
    let mut slice = fixture(document());
    slice.scene = ArtState::Ready {
        path: path.to_string_lossy().into_owned(),
        width: 64,
        height: 96,
        moving: false,
        page: None,
    };
    slice.hero = slice.scene.clone();
    for (w, h) in [(1920, 1080), (2560, 1080), (1280, 960), (412, 915)] {
        shot(
            &format!("lobby-{w}x{h}"),
            size(px(w as f32), px(h as f32)),
            ThemeMode::Dark,
            |window, cx| page(au_ui_kit::home(), engine(slice.clone()), window, cx).1,
        );
    }
}
