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
            page(engine(slice.clone()), window, cx).1
        })
        .expect("picture");
        let clear = image.get_pixel(0, 0);
        for tile in &solved.tiles {
            // One pixel of rounding is allowed at each edge. Sample inside and in each adjoining gap.
            let left = tile.x.round() as u32;
            let top = tile.y.round() as u32;
            let right = (tile.x + tile.w).round() as u32;
            let bottom = (tile.y + tile.h).round() as u32;
            for (x, y) in [(left + 2, top + 2), (right - 3, bottom - 3)] {
                assert_ne!(image.get_pixel(x, y), clear, "{w}x{h} {tile:?}");
            }
            for (x, y) in [
                (left - 2, top + 2),
                (left + 2, top - 2),
                (right + 1, bottom - 3),
                (right - 3, bottom + 1),
            ] {
                assert_eq!(image.get_pixel(x, y), clear, "{w}x{h} {tile:?}");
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
        let look = Arc::make_mut(&mut slice.skin)
            .looks
            .get_mut(&au_contracts::home::Variant::Tile)
            .expect("tile");
        look.corner_size = 3.;
        look.corner = au_contracts::home::Corner::Round;
        look.frosted = false;
        look.fill = au_contracts::home::Paint::Solid("accentSoft".into());
        draw(size(px(640.), px(360.)), ThemeMode::Dark, |window, cx| {
            page(engine(slice), window, cx).1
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
            |window, cx| page(engine(slice.clone()), window, cx).1,
        );
    }
}
