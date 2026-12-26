//! What the picture caches rely on: a texture that is given back stays for as long as a view shows it, also a view that
//! is only shown again and not drawn anew. So nobody has to draw the whole window when a cover is thrown out.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, RenderImage, StyleRefinement,
    Styled as _, TestAppContext, Window, div, img, px,
};
use image::{Frame, RgbaImage};

struct Page {
    cover: Option<Arc<RenderImage>>,
    drawn: usize,
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.drawn += 1;
        div()
            .size(px(50.))
            .children(self.cover.clone().map(|cover| img(cover).size(px(40.))))
    }
}

struct Around {
    page: Entity<Page>,
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(self.page.clone().cached(StyleRefinement::default().size(px(50.))))
    }
}

#[gpui_kit::test]
fn a_texture_stays_for_as_long_as_a_view_shows_it(cx: &mut TestAppContext) {
    let cover = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(8, 8))]));
    let shown = cover.clone();
    let (around, cx) = cx.add_window_view(move |_, cx| Around {
        page: cx.new(|_| Page {
            cover: Some(shown),
            drawn: 0,
        }),
    });
    cx.run_until_parked();
    let page = around.read_with(cx, |around, _| around.page.clone());
    let there = |cx: &mut gpui_kit::VisualTestContext| cx.update(|window, _| window.has_image_atlas_entry(&cover));
    assert!(there(cx));

    let before = page.read_with(cx, |page, _| page.drawn);
    cx.update(|_, cx| cx.drop_image(cover.clone(), None));
    for _ in 0..3 {
        around.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    assert_eq!(page.read_with(cx, |page, _| page.drawn), before, "only shown again");
    assert!(there(cx), "it is still on screen");

    page.update(cx, |page, cx| {
        page.cover = None;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!there(cx), "nobody shows it any more");
}
