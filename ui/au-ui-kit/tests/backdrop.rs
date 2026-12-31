//! Tests for the shared blurred backdrop: smoothness, contrast, single blur per cover, and aligned frosted sheets.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::engine::{CoverData, Query, QueryResult, ThemeSlice};
use au_contracts::ids::CoverId;
use au_contracts::theme::{Rgba, ThemeMode, ThemeTokens};
use au_testkit::FakeEngine;
use au_ui_kit::backdrop::{self, FrostLevel, frosted, process_pixels, veil, worst_contrast};
use au_ui_kit::testing::{draw, theme};
use au_ui_kit::{Nav, UiCx, home, set_theme};
use gpui_kit::component::Root;
use gpui_kit::{
    AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
    Window, div, px, size,
};
use image::RgbaImage;

fn hard_halves(side: u32, left: [u8; 4], right: [u8; 4]) -> RgbaImage {
    let mut image = RgbaImage::new(side, side);
    for y in 0..side {
        for x in 0..side {
            let colour = if x < side / 2 { left } else { right };
            image.put_pixel(x, y, image::Rgba(colour));
        }
    }
    image
}

fn png_bytes(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image.clone())
        .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
        .expect("encode cover PNG");
    bytes
}

#[test]
fn blur_is_smooth_and_wide() {
    let cover = hard_halves(256, [0, 0, 0, 255], [255, 255, 255, 255]);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let tokens = theme(mode).tokens;
        let is_dark = mode != ThemeMode::Light;
        let out = process_pixels(&cover, tokens.ink_muted, tokens.veil, is_dark);
        let (w, h) = out.dimensions();
        assert!(w >= 256 && h >= 256, "upscaled cleanly: {w}x{h}");

        let mut max_step = 0u8;
        for y in 0..h {
            for x in 0..w {
                let p = out.get_pixel(x, y).0;
                if x + 1 < w {
                    let q = out.get_pixel(x + 1, y).0;
                    for c in 0..3 {
                        max_step = max_step.max(p[c].abs_diff(q[c]));
                    }
                }
                if y + 1 < h {
                    let q = out.get_pixel(x, y + 1).0;
                    for c in 0..3 {
                        max_step = max_step.max(p[c].abs_diff(q[c]));
                    }
                }
            }
        }
        assert!(
            max_step <= 2,
            "{mode:?}: neighbouring pixel step {max_step} exceeds 2 of 255"
        );

        let left_luma = out.get_pixel(0, h / 2).0[0];
        let right_luma = out.get_pixel(w - 1, h / 2).0[0];
        assert!(
            left_luma < right_luma,
            "{mode:?}: blur should keep left darker than right ({left_luma} vs {right_luma})"
        );
    }
}

#[test]
fn text_reads_on_the_worst_spot() {
    let cases = [
        (
            "white",
            RgbaImage::from_pixel(128, 128, image::Rgba([255, 255, 255, 255])),
        ),
        ("black", RgbaImage::from_pixel(128, 128, image::Rgba([0, 0, 0, 255]))),
        ("red-green", hard_halves(128, [255, 0, 0, 255], [0, 255, 0, 255])),
        (
            "grey",
            RgbaImage::from_pixel(128, 128, image::Rgba([128, 128, 128, 255])),
        ),
    ];

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let tokens = theme(mode).tokens;
        let is_dark = mode != ThemeMode::Light;
        for (name, cover) in &cases {
            let out = process_pixels(cover, tokens.ink_muted, tokens.veil, is_dark);
            let worst = worst_contrast(&out, tokens.ink_muted, tokens.veil);
            assert!(
                worst >= 4.5,
                "{mode:?} on {name} cover: worst contrast {worst:.2}:1 is below 4.5:1"
            );
        }
    }
}

struct ManySheets;

impl Render for ManySheets {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        backdrop::sync(window, cx);
        div()
            .relative()
            .size_full()
            .child(veil())
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(0.0))
                    .w(px(200.0))
                    .h_full()
                    .overflow_hidden()
                    .child(frosted(FrostLevel::Sheet)),
            )
            .child(
                div()
                    .absolute()
                    .right(px(20.0))
                    .top(px(60.0))
                    .w(px(360.0))
                    .h(px(400.0))
                    .rounded(px(20.0))
                    .overflow_hidden()
                    .child(frosted(FrostLevel::Strong).rounded(px(20.0))),
            )
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .bottom(px(0.0))
                    .w_full()
                    .h(px(72.0))
                    .overflow_hidden()
                    .child(frosted(FrostLevel::Sheet)),
            )
    }
}

fn frame(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
}

#[gpui_kit::test]
fn one_blur_per_cover(cx: &mut TestAppContext) {
    let engine = FakeEngine::new();
    let cover_one = png_bytes(&hard_halves(128, [220, 60, 120, 255], [40, 200, 160, 255]));
    let cover_two = png_bytes(&hard_halves(128, [50, 90, 220, 255], [240, 190, 70, 255]));
    engine.answer(
        Query::Cover {
            id: CoverId(1),
            px: 512,
        },
        QueryResult::Cover(CoverData::Bytes(cover_one)),
    );
    engine.answer(
        Query::Cover {
            id: CoverId(2),
            px: 512,
        },
        QueryResult::Cover(CoverData::Bytes(cover_two)),
    );

    cx.update(|cx| {
        au_ui_kit::init(cx);
        let ui = UiCx {
            engine: engine.clone(),
            nav: Nav::new(home(), cx),
        };
        ui.share(cx);
        set_theme(
            &ThemeSlice {
                backdrop: Some(CoverId(1)),
                ..theme(ThemeMode::Dark)
            },
            cx,
        );
    });

    let (_, vcx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| ManySheets);
        Root::new(view, window, cx)
    });
    vcx.simulate_resize(size(px(1280.0), px(800.0)));
    for _ in 0..8 {
        frame(vcx);
    }

    assert_eq!(
        vcx.read(backdrop::blur_count),
        1,
        "many sheets and many frames must blur the cover only once"
    );
    let first_weak = {
        let first = vcx.read(backdrop::current).expect("first backdrop is loaded");
        Arc::downgrade(&first)
    };

    // Change only the accent colour while keeping the same cover, ink_muted and veil.
    vcx.update(|_, cx| {
        let base = theme(ThemeMode::Dark);
        let mut tokens = *base.tokens;
        tokens.accent = Rgba(0x44AAFFFF);
        set_theme(
            &ThemeSlice {
                backdrop: Some(CoverId(1)),
                tokens: Arc::new(tokens),
                ..base
            },
            cx,
        );
    });
    for _ in 0..5 {
        frame(vcx);
    }
    assert_eq!(
        vcx.read(backdrop::blur_count),
        1,
        "accent changes without new cover/veil/ink_muted must not re-blur"
    );

    // Switch to a second cover and let the old picture be released.
    vcx.update(|_, cx| {
        set_theme(
            &ThemeSlice {
                backdrop: Some(CoverId(2)),
                ..theme(ThemeMode::Dark)
            },
            cx,
        );
    });
    frame(vcx);
    frame(vcx);
    vcx.update(|window, cx| backdrop::drain_retired(Some(window), cx));
    frame(vcx);

    assert_eq!(vcx.read(backdrop::blur_count), 2);
    assert!(
        first_weak.upgrade().is_none(),
        "the previous blurred picture must be dropped once replaced"
    );
}

struct PositionedSheet {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    show_sheet: bool,
}

impl Render for PositionedSheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        backdrop::sync(window, cx);
        let mut root = div().relative().size_full().child(veil());
        if self.show_sheet {
            root = root.child(
                div()
                    .absolute()
                    .left(px(self.x))
                    .top(px(self.y))
                    .w(px(self.w))
                    .h(px(self.h))
                    .overflow_hidden()
                    .child(frosted(FrostLevel::Sheet)),
            );
        }
        root
    }
}

fn matched_theme() -> ThemeSlice {
    let base = theme(ThemeMode::Dark);
    let mut tokens: ThemeTokens = *base.tokens;
    // Match sheet and veil so an aligned frosted slice must reproduce the exact pixels behind it.
    tokens.veil = Rgba(0x0F111766);
    tokens.sheet = tokens.veil;
    ThemeSlice {
        backdrop: Some(CoverId(9)),
        tokens: Arc::new(tokens),
        reduce_motion: true,
        ..base
    }
}

struct Stage(bool);

impl Render for Stage {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().relative().size_full().child(veil().detailed().monochrome(self.0))
    }
}

#[test]
fn visualizer_light_preserves_cover_colours_and_can_desaturate_in_place() {
    for mono in [false, true] {
        let image = draw(size(px(384.), px(216.)), ThemeMode::Dark, move |_, cx| {
            let album = hard_halves(128, [248, 20, 20, 255], [15, 35, 255, 255]);
            backdrop::set_image(CoverId(9), album, cx);
            cx.new(|_| Stage(mono)).into()
        })
        .expect("draw visualizer cover");
        let left = image.get_pixel(36, 108).0;
        let right = image.get_pixel(348, 108).0;
        if mono {
            assert!(left[0].abs_diff(left[2]) <= 1 && right[0].abs_diff(right[2]) <= 1);
        } else {
            assert!(left[0] > left[2] && right[2] > right[0]);
        }
        assert!(
            image
                .pixels()
                .all(|p| backdrop::relative_luminance([p[0] as f32, p[1] as f32, p[2] as f32]) < 0.067)
        );
    }
}

#[test]
fn sheet_shows_what_is_behind_it() {
    let cover = hard_halves(256, [255, 20, 20, 255], [20, 20, 255, 255]);

    for (win_w, win_h, sx, sy, sw, sh) in [
        (640.0, 400.0, 24.0, 40.0, 180.0, 220.0),
        (640.0, 400.0, 430.0, 120.0, 180.0, 220.0),
        (800.0, 320.0, 560.0, 40.0, 200.0, 240.0),
    ] {
        let cover_a = cover.clone();
        let reference = draw(size(px(win_w), px(win_h)), ThemeMode::Dark, move |_, cx| {
            set_theme(&matched_theme(), cx);
            backdrop::set_image(CoverId(9), cover_a, cx);
            cx.new(|_| PositionedSheet {
                x: sx,
                y: sy,
                w: sw,
                h: sh,
                show_sheet: false,
            })
            .into()
        })
        .expect("draw reference");

        let cover_b = cover.clone();
        let with_sheet = draw(size(px(win_w), px(win_h)), ThemeMode::Dark, move |_, cx| {
            set_theme(&matched_theme(), cx);
            backdrop::set_image(CoverId(9), cover_b, cx);
            cx.new(|_| PositionedSheet {
                x: sx,
                y: sy,
                w: sw,
                h: sh,
                show_sheet: true,
            })
            .into()
        })
        .expect("draw with sheet");

        let mut max_diff = 0u8;
        for py in (sy as u32 + 4)..((sy + sh) as u32 - 4) {
            for px_x in (sx as u32 + 4)..((sx + sw) as u32 - 4) {
                let a = reference.get_pixel(px_x, py).0;
                let b = with_sheet.get_pixel(px_x, py).0;
                for c in 0..3 {
                    max_diff = max_diff.max(a[c].abs_diff(b[c]));
                }
            }
        }
        assert!(
            max_diff <= 6,
            "sheet at ({sx},{sy},{sw}x{sh}) in {win_w}x{win_h} drifted by {max_diff} levels from what lies behind it"
        );
    }
}
