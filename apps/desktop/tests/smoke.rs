//! Can this machine draw a picture without opening a window? All pictures in tests depend on it.

use std::sync::Arc;

// One by one, because `gpui_kit::*` would also bring a `test` that hides Rust's own.
use gpui_kit::{Context, HeadlessAppContext, Render, Result, Window, div, prelude::*, px, rgb, size};
use gpui_renderer_wgpu::{CosmicTextSystem, WgpuHeadlessRenderer};

struct Tile;

impl Render for Tile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let square = div().size(px(100.)).bg(rgb(0xe9b44c));
        div().size_full().p(px(20.)).bg(rgb(0x1b1d21)).child(square)
    }
}

fn picture() -> Result<image::RgbaImage> {
    let text = Arc::new(CosmicTextSystem::new_without_system_fonts("none"));
    let mut cx =
        HeadlessAppContext::with_platform(text, Arc::new(()), || Ok(Some(Box::new(WgpuHeadlessRenderer::new()?))));
    let window = cx.open_window(size(px(400.), px(240.)), |_, cx| cx.new(|_| Tile))?;
    cx.run_until_parked();
    cx.capture_screenshot(window.into())
}

#[test]
fn draws_without_a_window() -> Result<()> {
    let first = picture()?;
    let (width, height) = first.dimensions();
    let at = |x: f32, y: f32| {
        let [r, g, b, _] = first[((width as f32 * x) as u32, (height as f32 * y) as u32)].0;
        [r, g, b]
    };
    assert_eq!(at(0.15, 0.25), [0xe9, 0xb4, 0x4c], "the square");
    assert_eq!(at(0.9, 0.9), [0x1b, 0x1d, 0x21], "the background");
    assert!(first == picture()?, "the second picture looks different");
    Ok(())
}
