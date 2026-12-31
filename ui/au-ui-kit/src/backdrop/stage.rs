//! Album light for the visualizer. Adapted from sympHH's backdrop.rs, see NOTICE.md.
use au_theme::palette::Rgb;
use au_theme::palette::album::Album;
use image::{RgbaImage, imageops};

use super::process::{dither, relative_luminance};

// The input blur has only 48 samples per side. Four samples per grid
// interval suffice for the warp; the renderer scales the finished texture.
const OUT_SIDE: u32 = 192;

pub(super) fn from_cover(image: &RgbaImage, dark: bool) -> Option<Album> {
    let scale = 128. / f64::from(image.width().max(image.height()).max(1));
    let side = |n| (f64::from(n) * scale).round().max(1.) as u32;
    let small = imageops::resize(
        image,
        side(image.width()),
        side(image.height()),
        imageops::FilterType::Nearest,
    );
    Album::from_pixels(
        small
            .pixels()
            .filter(|p| p[3] >= 16)
            .map(|p| Rgb::new(p[0], p[1], p[2])),
        dark,
    )
}

// Give the cover's brightest colours room to glow without washing out the
// controls. Do the tone mapping on the small grid before interpolating.
fn toned(rgb: [f32; 3], dark: bool) -> [f32; 3] {
    let [r, g, b] = rgb;
    let grey = 0.299 * r + 0.587 * g + 0.114 * b;
    let mut rich = rgb.map(|c| (grey + 1.7 * (c - grey)).clamp(0.0, 255.0));
    if !dark {
        return rich.map(|c| 199.0 + c * 0.20);
    }
    let [r, g, b] = rich;
    if r > b && g > b {
        let warmth = ((1.15 * r - g) / (0.3 * r)).clamp(0.0, 1.0);
        rich[1] -= 0.45 * warmth * (g - b);
    }
    let light = relative_luminance(rich);
    let target = 0.058 * (1.0 - (-light / (0.058 * 2.6)).exp());
    let scale = (target / light.max(0.0001)).min(1.0).powf(1.0 / 2.4);
    let mut toned = rich.map(|c| (c * scale).max(12.0));
    while relative_luminance(toned) > 0.058 {
        toned = toned.map(|c| c * 0.97);
    }
    toned
}

pub(super) fn album_light(image: &RgbaImage, dark: bool, radius: usize) -> RgbaImage {
    const GRID: u32 = 48;
    let small = imageops::resize(image, GRID, GRID, imageops::FilterType::Triangle);
    let soft = imageops::blur(&small, radius as f32 * 0.9);
    let pixels: Vec<_> = soft
        .pixels()
        .map(|p| toned([p[0].into(), p[1].into(), p[2].into()], dark))
        .collect();
    // Cache the two sine offsets. Each row/column shares one bend.
    let unit = |i: u32| i as f32 / (OUT_SIDE - 1) as f32;
    let dx: Vec<_> = (0..OUT_SIDE).map(|y| 0.16 * (4.1 * unit(y) + 0.6).sin()).collect();
    let dy: Vec<_> = (0..OUT_SIDE).map(|x| 0.14 * (3.7 * unit(x) + 2.1).sin()).collect();
    let coord = |v: f32| v.clamp(0.0, 1.0) * (GRID - 1) as f32;
    RgbaImage::from_fn(OUT_SIDE, OUT_SIDE, |x, y| {
        let (u, v) = (unit(x), unit(y));
        let sx = coord(u + dx[y as usize]);
        let sy = coord(v + dy[x as usize]);
        let at = |i: u32, j: u32| pixels[(j.min(GRID - 1) * GRID + i.min(GRID - 1)) as usize];
        let (i, j) = (sx as u32, sy as u32);
        let (a, b, c, d) = (at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1));
        let edge = 0.76 * ((u - 0.5).powi(2) + (v - 0.5).powi(2));
        let noise = dither(x, y) * 1.8;
        let channel = |k: usize| {
            let top = a[k] + (b[k] - a[k]) * sx.fract();
            let bottom = c[k] + (d[k] - c[k]) * sx.fract();
            let value = top + (bottom - top) * sy.fract();
            let shade = if dark {
                value * (1.0 - edge)
            } else {
                value + (255.0 - value) * edge
            };
            (shade + noise).round() as u8
        };
        image::Rgba([channel(0), channel(1), channel(2), 255])
    })
}
