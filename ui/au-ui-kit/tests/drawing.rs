//! A drawing on a tile gets another size with every move of the sidebar. Only the one that is shown may stay.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use au_ui_kit::drawing::{drawing, drawings};
use gpui_kit::{
    Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window,
    div, px, size,
};

const SETTLED: Duration = Duration::from_millis(400);

struct Tile {
    /// What is drawn, and its side.
    drawn: Vec<(&'static str, f32)>,
    asked: Rc<Cell<usize>>,
}

impl Render for Tile {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut base = div().size_full();
        for (colour, side) in self.drawn.clone() {
            let asked = self.asked.clone();
            let svg = move |w: u32, h: u32| {
                asked.set(asked.get() + 1);
                format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect x="{}" width="4" height="4" fill="{colour}"/></svg>"#,
                    w / 2
                )
            };
            let area = size(px(side), px(side));
            if let Some(drawing) = drawing(colour, area, svg, window, cx) {
                base = base.child(div().size(px(side)).child(drawing.element()));
            }
        }
        base
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    drawn: Vec<(&'static str, f32)>,
) -> (Entity<Tile>, Rc<Cell<usize>>, &'a mut VisualTestContext) {
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    let (tile, cx) = cx.add_window_view(move |_, _| Tile { drawn, asked: count });
    cx.run_until_parked();
    (tile, asked, cx)
}

fn show(tile: &Entity<Tile>, drawn: Vec<(&'static str, f32)>, cx: &mut VisualTestContext) {
    tile.update(cx, |tile, cx| {
        tile.drawn = drawn;
        cx.notify();
    });
    cx.run_until_parked();
}

fn settle(tile: &Entity<Tile>, cx: &mut VisualTestContext) {
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    // Something else on the tile changes, as the clock or the song does.
    tile.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_moving_tile_is_not_drawn_at_every_step(cx: &mut TestAppContext) {
    let (tile, asked, cx) = open(cx, vec![("red", 100.)]);
    assert_eq!(asked.get(), 1);
    let mut most = 0;
    for step in 1..=20 {
        show(&tile, vec![("red", 100. + step as f32)], cx);
        most = most.max(cx.update(|_, cx| drawings(cx)));
    }
    assert_eq!(most, 1, "the first one stands in for all");
    settle(&tile, cx);
    assert_eq!(cx.update(|_, cx| drawings(cx)), 1, "only the last size is kept");
    let before = asked.get();
    show(&tile, vec![("red", 120.)], cx);
    assert_eq!(asked.get(), before, "and it is the one that is shown");
}

#[gpui_kit::test]
fn there_and_back_ten_times_keeps_one(cx: &mut TestAppContext) {
    let (tile, _, cx) = open(cx, vec![("red", 100.)]);
    for _ in 0..10 {
        for side in [140., 100.] {
            show(&tile, vec![("red", side)], cx);
            settle(&tile, cx);
            assert_eq!(cx.update(|_, cx| drawings(cx)), 1);
        }
    }
}

#[gpui_kit::test]
fn another_skin_lets_the_old_one_go(cx: &mut TestAppContext) {
    let (tile, _, cx) = open(cx, vec![("red", 100.), ("blue", 50.)]);
    assert_eq!(cx.update(|_, cx| drawings(cx)), 2);
    show(&tile, vec![("green", 100.)], cx);
    show(&tile, vec![("green", 100.)], cx);
    assert_eq!(cx.update(|_, cx| drawings(cx)), 1);
    show(&tile, Vec::new(), cx);
    show(&tile, Vec::new(), cx);
    assert_eq!(cx.update(|_, cx| drawings(cx)), 0);
}

#[gpui_kit::test]
fn one_drawing_in_two_sizes_keeps_both(cx: &mut TestAppContext) {
    let both = || vec![("red", 100.), ("red", 40.)];
    let (tile, asked, cx) = open(cx, both());
    settle(&tile, cx);
    settle(&tile, cx);
    let before = asked.get();
    for _ in 0..5 {
        settle(&tile, cx);
    }
    assert_eq!(asked.get(), before, "neither throws the other out");
    assert_eq!(cx.update(|_, cx| drawings(cx)), 2);
}
