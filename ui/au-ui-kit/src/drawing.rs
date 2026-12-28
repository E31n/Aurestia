//! Still drawings of a skin, kept as one picture in the size they are shown in.
//!
//! GPUI's `svg()` keeps a mask of everything it has ever drawn, in every size, for as long as the window stays on its
//! display. That suits icons. A drawing on a tile gets another size with every move of the sidebar, and there are dozens.
//! A picture is let go as soon as nobody holds it, so here the element that shows it is the one that holds it.

use std::collections::{HashMap, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher as _};
use std::sync::{Arc, Weak};
use std::time::Duration;

use gpui_kit::{
    App, Bounds, Context, DevicePixels, Global, IntoElement, Pixels, RenderImage, Size, Styled as _, SvgRenderer,
    SvgSize, Task, Window, canvas, point, px, size,
};
use image::{Frame, RgbaImage};

/// A size has to stay for so long before anything is drawn for it. Until then the drawing of another size is stretched.
const SETTLE: Duration = Duration::from_millis(140);
const LONGEST: f32 = 4096.;
/// Of drawings that take long, the last ones stay while another page is open. The lobby is there at once afterwards.
const RECENT: usize = 10 << 20;

/// In pixels of the display.
type Side = (u32, u32);

pub struct Drawing {
    /// Only the part with something in it, and where that lies. `None`: there is nothing to see.
    image: Option<(Arc<RenderImage>, [u32; 4])>,
    whole: Side,
}

impl Drawing {
    fn bytes(&self) -> usize {
        self.image
            .as_ref()
            .map_or(0, |(_, [_, _, w, h])| *w as usize * *h as usize * 4)
    }

    /// Over the parent.
    pub fn element(self: Arc<Self>) -> impl IntoElement {
        canvas(|_, _, _| (), move |bounds, (), window, _| self.paint(bounds, window)).size_full()
    }

    /// Pixel for pixel when it was made for this size.
    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window) {
        let Some((image, [x, y, w, h])) = &self.image else {
            return;
        };
        let scale = window.scale_factor();
        let (left, top) = (area.origin.x.as_f32() * scale, area.origin.y.as_f32() * scale);
        let shown = (area.size.width.as_f32() * scale, area.size.height.as_f32() * scale);
        let (left, top, across, down) = if fits(self.whole, shown) {
            (left.round(), top.round(), 1., 1.)
        } else {
            (left, top, shown.0 / self.whole.0 as f32, shown.1 / self.whole.1 as f32)
        };
        let place = Bounds::new(
            point(
                px((left + *x as f32 * across) / scale),
                px((top + *y as f32 * down) / scale),
            ),
            size(px(*w as f32 * across / scale), px(*h as f32 * down / scale)),
        );
        if let Err(error) = window.paint_image(place, place, Default::default(), image.clone(), 0, false) {
            tracing::debug!(%error, "could not show a drawing");
        }
    }
}

/// The drawing in `area`, or for a moment one of another size. `identity` is what is drawn, whatever the size.
/// `svg` writes a whole document for a size in pixels, and is only asked when that size is new.
pub fn drawing(
    identity: impl Hash,
    area: Size<Pixels>,
    svg: impl FnOnce(u32, u32) -> String,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<Drawing>> {
    find(identity, area, svg, true, window, cx)
}

/// The same for one with a blur or a photograph in it, which would hold up the frame. There is nothing until it is done.
pub fn slow_drawing(
    identity: impl Hash,
    area: Size<Pixels>,
    svg: impl FnOnce(u32, u32) -> String,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<Drawing>> {
    let found = find(identity, area, svg, false, window, cx);
    if let Some(drawing) = &found {
        cx.default_global::<Recent>().touch(drawing);
    }
    found
}

fn find(
    identity: impl Hash,
    area: Size<Pixels>,
    svg: impl FnOnce(u32, u32) -> String,
    at_once: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<Arc<Drawing>> {
    if area.width <= px(0.) || area.height <= px(0.) {
        return None;
    }
    let whole = pixels(area, window.scale_factor());
    let id = hash(identity);
    let kept = window.use_keyed_state(("drawing", id), cx, |_, cx| {
        cx.on_release(|kept: &mut Kept, cx| kept.release_where(|_| true, cx))
            .detach();
        Kept::default()
    });
    kept.update(cx, |kept, cx| kept.get(id, whole, svg, at_once, cx))
}

fn hash(what: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

/// The part of an SVG with something in it: left, top, right and bottom, from 0 to 1. A little more rather than less.
pub fn extent(svg: &str, cx: &mut App) -> Option<[f32; 4]> {
    const SIDE: u32 = 128;
    /// More than all skins have together.
    const MOST: usize = 4096;
    let id = hash(svg);
    if let Some(known) = cx.default_global::<Extents>().0.get(&id) {
        return *known;
    }
    let found = draw(svg, (SIDE, SIDE), &cx.svg_renderer()).and_then(|drawing| {
        let (_, [x, y, w, h]) = drawing.image?;
        let part = |v: u32| v.min(SIDE) as f32 / SIDE as f32;
        Some([
            part(x.saturating_sub(1)),
            part(y.saturating_sub(1)),
            part(x + w + 1),
            part(y + h + 1),
        ])
    });
    let known = &mut cx.default_global::<Extents>().0;
    if known.len() >= MOST {
        known.clear();
    }
    known.insert(id, found);
    found
}

#[derive(Default)]
struct Extents(HashMap<u64, Option<[f32; 4]>>);

impl Global for Extents {}

#[derive(Default)]
struct Recent(VecDeque<Arc<Drawing>>);

impl Global for Recent {}

impl Recent {
    fn touch(&mut self, drawing: &Arc<Drawing>) {
        self.0.retain(|known| !Arc::ptr_eq(known, drawing));
        self.0.push_back(drawing.clone());
        let mut bytes: usize = self.0.iter().map(|known| known.bytes()).sum();
        while bytes > RECENT
            && let Some(old) = self.0.pop_front()
        {
            bytes -= old.bytes();
        }
    }
}

/// The layout may round a side up or down. Stretching by that one pixel would only blur.
fn fits((w, h): Side, shown: (f32, f32)) -> bool {
    (w as f32 - shown.0).abs() <= 1. && (h as f32 - shown.1).abs() <= 1.
}

fn pixels(area: Size<Pixels>, scale: f32) -> Side {
    let (w, h) = (area.width.as_f32() * scale, area.height.as_f32() * scale);
    let fit = (LONGEST / w.max(h)).min(1.);
    let side = |v: f32| (v * fit).round().max(1.) as u32;
    (side(w), side(h))
}

/// What one element shows. Usually a single drawing.
#[derive(Default)]
struct Kept {
    shown: Vec<Shown>,
    /// Counts the requests.
    now: u64,
    wanted: Option<(Side, Task<()>)>,
}

struct Shown {
    drawing: Arc<Drawing>,
    used: u64,
}

impl Kept {
    /// What stays in `Recent` needs no texture until it is shown again.
    fn release_where(&mut self, unused: impl FnMut(&mut Shown) -> bool, cx: &mut App) {
        for shown in self.shown.extract_if(.., unused) {
            if let Some((image, _)) = &shown.drawing.image {
                cx.drop_image(image.clone(), None);
            }
        }
    }

    fn get(
        &mut self,
        id: u64,
        whole: Side,
        svg: impl FnOnce(u32, u32) -> String,
        at_once: bool,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Drawing>> {
        self.now += 1;
        if let Some(found) = self.exact(whole, cx) {
            return Some(found);
        }
        if let Some(found) = Shared::get(cx, id, whole) {
            return Some(self.keep(found));
        }
        let now = self.now;
        let largest = |shown: &&mut Shown| u64::from(shown.drawing.whole.0) * u64::from(shown.drawing.whole.1);
        let other = self.shown.iter_mut().max_by_key(largest).map(|shown| {
            shown.used = now;
            shown.drawing.clone()
        });
        if other.is_none() && at_once {
            let made = Arc::new(draw(&svg(whole.0, whole.1), whole, &cx.svg_renderer())?);
            Shared::put(cx, id, &made);
            return Some(self.keep(made));
        }
        if self.wanted.as_ref().is_none_or(|(size, _)| *size != whole) {
            let wait = other.is_some().then_some(SETTLE);
            self.wanted = Some((whole, Self::later(id, whole, svg(whole.0, whole.1), wait, cx)));
        }
        other
    }

    fn later(id: u64, whole: Side, svg: String, wait: Option<Duration>, cx: &mut Context<Self>) -> Task<()> {
        let renderer = cx.svg_renderer();
        cx.spawn(async move |kept, cx| {
            if let Some(wait) = wait {
                cx.background_executor().timer(wait).await;
            }
            let made = cx
                .background_executor()
                .spawn(async move { draw(&svg, whole, &renderer) })
                .await;
            let _ = kept.update(cx, |kept, cx| {
                // What cannot be drawn stays wanted, or it would be tried again with every frame.
                let Some(made) = made.map(Arc::new) else { return };
                kept.wanted = None;
                Shared::put(cx, id, &made);
                kept.keep(made);
                cx.notify();
            });
        })
    }

    /// Whatever nobody asked for since this one was asked for last is of a size that is gone.
    fn exact(&mut self, whole: Side, cx: &mut App) -> Option<Arc<Drawing>> {
        let found = self.shown.iter_mut().find(|s| s.drawing.whole == whole)?;
        let last = std::mem::replace(&mut found.used, self.now);
        let drawing = found.drawing.clone();
        self.release_where(|shown| shown.used < last, cx);
        Some(drawing)
    }

    fn keep(&mut self, drawing: Arc<Drawing>) -> Arc<Drawing> {
        self.shown.push(Shown {
            drawing: drawing.clone(),
            used: self.now,
        });
        drawing
    }
}

/// Many tiles carry the same ornament. They share its picture, but none of them is kept from here.
#[derive(Default)]
struct Shared(HashMap<(u64, Side), Weak<Drawing>>);

impl Global for Shared {}

impl Shared {
    fn get(cx: &mut App, id: u64, whole: Side) -> Option<Arc<Drawing>> {
        cx.default_global::<Self>().0.get(&(id, whole))?.upgrade()
    }

    fn put(cx: &mut App, id: u64, drawing: &Arc<Drawing>) {
        let known = &mut cx.default_global::<Self>().0;
        known.retain(|_, drawing| drawing.strong_count() > 0);
        known.insert((id, drawing.whole), Arc::downgrade(drawing));
    }
}

/// Drop the warm raster cache after the hidden window has retired its frame.
/// Drawings still displayed by another window have a live owner there.
pub(crate) fn trim_idle(cx: &mut App) {
    cx.default_global::<Recent>().0.clear();
    cx.default_global::<Shared>()
        .0
        .retain(|_, drawing| drawing.strong_count() > 0);
}

/// The drawings that are on screen somewhere, for tests.
pub fn drawings(cx: &App) -> usize {
    cx.try_global::<Shared>()
        .map_or(0, |known| known.0.values().filter(|d| d.strong_count() > 0).count())
}

fn draw(svg: &str, whole: Side, renderer: &SvgRenderer) -> Option<Drawing> {
    let side = |v: u32| DevicePixels(i32::try_from(v).unwrap_or(i32::MAX));
    let made = renderer
        .parse_svg(svg.as_bytes())
        .and_then(|parsed| renderer.render_parsed(&parsed, SvgSize::ExactSize(size(side(whole.0), side(whole.1)))));
    match made {
        Ok(image) => Some(Drawing {
            image: crop(image, whole),
            whole,
        }),
        Err(error) => {
            tracing::debug!(%error, "a drawing cannot be read");
            None
        }
    }
}

/// Most drawings leave most of their box empty, and that would take as much memory as the rest.
fn crop(image: Arc<RenderImage>, (w, h): Side) -> Option<(Arc<RenderImage>, [u32; 4])> {
    let bytes = image.as_bytes(0)?;
    let row = w as usize * 4;
    let (mut left, mut right, mut top, mut bottom) = (w, 0, h, 0);
    for (y, line) in (0..h).zip(bytes.chunks_exact(row)) {
        let line = line.as_chunks::<4>().0;
        let seen = |pixel: &[u8; 4]| pixel[3] > 0;
        let Some(first) = line.iter().position(seen) else {
            continue;
        };
        let last = line.iter().rposition(seen).unwrap_or(first);
        left = left.min(first as u32);
        right = right.max(last as u32 + 1);
        top = top.min(y);
        bottom = y + 1;
    }
    if left >= right {
        return None;
    }
    // Preserve the two-by-two sampling grid when a small drawing is displayed at half size.
    left &= !1;
    top &= !1;
    right = right.next_multiple_of(2).min(w);
    bottom = bottom.next_multiple_of(2).min(h);
    let (wide, high) = (right - left, bottom - top);
    if (wide, high) == (w, h) {
        return Some((image, [0, 0, w, h]));
    }
    let mut part = Vec::with_capacity(wide as usize * high as usize * 4);
    for line in bytes.chunks_exact(row).skip(top as usize).take(high as usize) {
        part.extend_from_slice(&line[left as usize * 4..right as usize * 4]);
    }
    let part = RgbaImage::from_raw(wide, high, part)?;
    Some((Arc::new(RenderImage::new([Frame::new(part)])), [left, top, wide, high]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn resizing_releases_the_old_texture_even_if_the_pixels_are_cached(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{ParentElement as _, Render, div};

        struct Tile(f32);

        impl Render for Tile {
            fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let area = size(px(self.0), px(self.0));
                let svg = |w, h| {
                    format!(
                        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="8" height="8"/></svg>"#
                    )
                };
                let drawing = slow_drawing("tile", area, svg, window, cx);
                div().size(px(self.0)).children(drawing.map(|d| d.element()))
            }
        }

        let (tile, cx) = cx.add_window_view(|_, _| Tile(40.));
        cx.run_until_parked();
        let old = cx
            .update(|_, cx| cx.default_global::<Recent>().0.front().cloned())
            .expect("drawn");
        let (image, _) = old.image.as_ref().expect("painted");
        assert!(cx.update(|window, _| window.has_image_atlas_entry(image)));
        tile.update(cx, |tile, cx| {
            tile.0 = 80.;
            cx.notify();
        });
        cx.run_until_parked();
        cx.executor().advance_clock(SETTLE * 2);
        cx.run_until_parked();
        tile.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        assert!(!cx.update(|window, _| window.has_image_atlas_entry(image)));
    }

    #[test]
    fn only_what_was_made_for_the_size_is_not_stretched() {
        let area = |w: f32, h: f32| size(px(w), px(h));
        let made = pixels(area(180.3, 90.), 2.);
        assert_eq!(made, (361, 180));
        assert!(fits(made, (360., 180.)) && fits(made, (361.4, 180.)));
        assert!(!fits(made, (363., 180.)));
        // Larger than anything is drawn. It keeps its proportions and has to be stretched.
        let made = pixels(area(6000., 3000.), 1.);
        assert_eq!(made, (4096, 2048));
        assert!(!fits(made, (6000., 3000.)));
    }

    #[test]
    fn the_empty_part_of_a_drawing_takes_no_memory() {
        let mut pixels = RgbaImage::new(100, 50);
        for (x, y) in [(20, 10), (29, 14)] {
            pixels.put_pixel(x, y, image::Rgba([1, 2, 3, 255]));
        }
        let (part, place) = crop(Arc::new(RenderImage::new([Frame::new(pixels)])), (100, 50)).expect("two pixels");
        assert_eq!(place, [20, 10, 10, 6]);
        assert_eq!(part.as_bytes(0).map(<[u8]>::len), Some(10 * 6 * 4));
        let nothing = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(4, 4))]));
        assert!(crop(nothing, (4, 4)).is_none());
    }
}
