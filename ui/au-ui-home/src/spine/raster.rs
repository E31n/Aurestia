use super::*;
use atlas::Region;
use geometry::{Bounds, Draw};
use image::Rgba;

fn sample(page: &RgbaImage, region: &Region, uv: Point) -> Color {
    let packed = region.packed();
    let axis = |i: usize| {
        let lo = (region.xy[i] / region.stride).floor();
        let hi = ((region.xy[i] + packed[i] - 1.) / region.stride).floor();
        let x = ((uv[i] - 0.5) / region.stride).clamp(lo, hi);
        (x as u32, (x + 1.).min(hi) as u32, x.fract())
    };
    let (x, x1, u) = axis(0);
    let (y, y1, v) = axis(1);
    let a = page.get_pixel(x, y);
    let b = page.get_pixel(x1, y);
    let c = page.get_pixel(x, y1);
    let d = page.get_pixel(x1, y1);
    std::array::from_fn(|i| {
        let top = a[i] as f32 * (1. - u) + b[i] as f32 * u;
        let bottom = c[i] as f32 * (1. - u) + d[i] as f32 * u;
        (top * (1. - v) + bottom * v) / 255.
    })
}

// Premultiplied throughout interpolation and compositing. A standalone
// transparent layer cannot add light to the scene behind the character.
fn blend(dst: &mut Rgba<u8>, src: Color, tint: Color, mode: u8) {
    let a = (src[3] * tint[3]).clamp(0., 1.);
    let b = dst[3] as f32 / 255.;
    let alpha = if mode == 1 { (a + b).min(1.) } else { a + b * (1. - a) };
    for i in 0..3 {
        let s = src[i] * tint[i] * tint[3];
        let d = dst[i] as f32 / 255.;
        let result = match mode {
            1 => s + d,
            2 => s * (1. - b) + d * (1. - a) + s * d,
            3 => s + d - s * d,
            _ => s + d * (1. - a),
        };
        dst[i] = (result.min(alpha) * 255. + 0.5) as u8;
    }
    dst[3] = (alpha * 255. + 0.5) as u8;
}

fn edge(a: Point, b: Point, p: Point) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

fn inside(e: f32, a: Point, b: Point) -> bool {
    e > 0. || (e == 0. && (a[1] < b[1] || (a[1] == b[1] && a[0] > b[0])))
}

struct Painter<'a> {
    canvas: &'a mut RgbaImage,
    page: &'a RgbaImage,
    region: &'a Region,
    mask: Option<&'a [u8]>,
    budget: &'a mut usize,
}

impl Painter<'_> {
    fn triangle(&mut self, mut p: [Point; 3], mut uv: [Point; 3], draw: &Draw<'_>) -> Option<()> {
        let area = edge(p[0], p[1], p[2]);
        if area.abs() < 1e-6 {
            return Some(());
        }
        if area < 0. {
            p.swap(0, 1);
            uv.swap(0, 1);
        }
        let [a, b, c] = p;
        let inv = area.abs().recip();
        let span = |i: usize, max: u32| {
            let low = a[i].min(b[i]).min(c[i]).floor() as u32;
            let high = a[i].max(b[i]).max(c[i]).ceil() as u32;
            low.min(max)..high.min(max)
        };
        let w = self.canvas.width();
        let xs = span(0, w);
        let ys = span(1, self.canvas.height());
        *self.budget = self.budget.checked_sub(xs.len() * ys.len())?;
        for y in ys {
            for x in xs.clone() {
                if self.mask.is_some_and(|m| m[(y * w + x) as usize] == 0) {
                    continue;
                }
                let pt = [x as f32 + 0.5, y as f32 + 0.5];
                let u = edge(b, c, pt);
                let v = edge(c, a, pt);
                let t = edge(a, b, pt);
                if !inside(u, b, c) || !inside(v, c, a) || !inside(t, a, b) {
                    continue;
                }
                let coord = std::array::from_fn(|i| (uv[0][i] * u + uv[1][i] * v + uv[2][i] * t) * inv);
                let coord = draw
                    .material
                    .as_ref()
                    .map_or(coord, |fx| fx.coord(coord, self.region.size));
                let mut color = sample(self.page, self.region, coord);
                if let Some(fx) = &draw.material {
                    let alpha = color[3] * (1. + fx.params[14][3]);
                    for c in &mut color[..3] {
                        *c *= alpha;
                    }
                }
                blend(self.canvas.get_pixel_mut(x, y), color, draw.color, draw.blend);
            }
        }
        Some(())
    }
}

// Even/odd scan conversion also handles concave clipping attachments.
fn clip(points: &[Point], w: u32, h: u32) -> Vec<u8> {
    let mut mask = vec![0; (w * h) as usize];
    let mut cuts = Vec::new();
    for y in 0..h {
        let scan = y as f32 + 0.5;
        cuts.clear();
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            if (a[1] > scan) != (b[1] > scan) {
                cuts.push(a[0] + (scan - a[1]) / (b[1] - a[1]) * (b[0] - a[0]));
            }
        }
        cuts.sort_unstable_by(f32::total_cmp);
        let at = |x: f32| (y * w + (((x - 0.5).ceil() as u32).min(w))) as usize;
        for pair in cuts.as_chunks::<2>().0 {
            mask[at(pair[0])..at(pair[1])].fill(1);
        }
    }
    mask
}

pub(super) fn render(
    canvas: &mut RgbaImage,
    atlas: &Atlas,
    draw: &[Draw<'_>],
    bounds: Bounds,
    height: u32,
) -> Option<RgbaImage> {
    let (w, h, scale) = bounds.frame_size(height.min(LOBBY_HEIGHT))?;
    if canvas.dimensions() != (w, h) {
        *canvas = RgbaImage::new(w, h);
    } else {
        canvas.fill(0);
    }
    let screen = |[x, y]: Point| [1. + (x - bounds.min[0]) * scale, 1. + (bounds.max[1] - y) * scale];
    let mut mask = None;
    let mut budget = 48_000_000usize;
    for (i, d) in draw.iter().enumerate() {
        let points: Vec<_> = d.points.iter().copied().map(screen).collect();
        let Some(region) = d.region else {
            budget = budget.checked_sub(points.len() * h as usize + (w * h) as usize)?;
            mask = Some((i, clip(&points, w, h)));
            continue;
        };
        if d.color[3] <= 0. {
            continue;
        }
        let mut paint = Painter {
            canvas,
            page: atlas.pages.get(region.page)?,
            region,
            mask: mask
                .as_ref()
                .filter(|(i, _)| Some(*i) == d.clip)
                .map(|(_, m)| m.as_slice()),
            budget: &mut budget,
        };
        for tri in d.triangles.as_chunks::<3>().0 {
            let [a, b, c] = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if a.max(b).max(c) >= points.len() || points.len() != d.uv.len() {
                continue;
            }
            paint.triangle([points[a], points[b], points[c]], [d.uv[a], d.uv[b], d.uv[c]], d)?;
        }
    }
    // GPUI owns the returned straight BGRA bytes. Reuse the scratch image.
    Some(RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = canvas.get_pixel(x, y).0;
        let straight = |c: u8| ((u32::from(c) * 255) / u32::from(a.max(1))).min(255) as u8;
        Rgba([straight(b), straight(g), straight(r), a])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn translucent_red_over_blue_and_additive() {
        let mut base = Rgba([0, 0, 255, 255]);
        blend(&mut base, [0.5, 0., 0., 0.5], WHITE, 0);
        assert_eq!(base.0, [128, 0, 128, 255]);
        blend(&mut base, [0., 0.5, 0., 0.5], WHITE, 1);
        assert_eq!(base.0, [128, 128, 128, 255]);
    }
    #[test]
    fn concave_mask_leaves_the_cutout_clear() {
        let mask = clip(&[[0., 0.], [2., 0.], [2., 1.], [1., 1.], [1., 2.], [0., 2.]], 2, 2);
        assert_eq!(mask, [1, 1, 1, 0]);
    }
}
