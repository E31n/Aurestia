//! Pure pixel math for the shared backdrop: smooth wide two-pass blur, smooth enlargement, fine noise and contrast clamp.
//!
//! No window or thread is needed here, so tests can check every step with plain pixel arrays on any platform.

use au_contracts::theme::Rgba;
use image::{RgbaImage, imageops::FilterType};

/// Working resolution for the blur passes. Wide enough to keep album composition, small enough to blur fast on wasm32.
pub const WORK_SIDE: u32 = 128;

/// Final resolution sent to the GPU. Large enough that bilinear/bicubic drawing on a desktop window shows no steps.
pub const OUT_SIDE: u32 = 512;

/// Target contrast ratio with a small cushion above 4.5:1 so 8-bit rounding never dips below 4.5.
const TARGET_CONTRAST: f32 = 4.65;

/// Radius of each box pass at `WORK_SIDE`. Six boxes (two passes of three) give sigma ~26.2 at 128 px (~105 at 512 px),
/// so even a black-to-white hard-half cover stays under 1.0/px before dithering and <= 2/px after dithering.
pub(super) const BOX_RADIUS: usize = 18;

/// Two passes of three box blurs approximate a wide Gaussian cleanly in O(W * H).
const BLUR_PASSES: usize = 2;
const BOXES_PER_PASS: usize = 3;

/// Maximum amplitude of the fine quantisation dither (in 0..255 levels) before rounding to `u8`.
/// With slope <= 1.0 and |dither| <= 0.45, |a - b| <= 1.90 < 2.0, so rounded neighbours never differ by more than 2.
const DITHER_HALF: f32 = 0.45;

/// Builds the ready-to-draw RGBA backdrop image from a decoded cover.
///
/// The result keeps `ink_muted` at least 4.5:1 against the worst spot when `veil` is painted over it.
pub fn process_pixels(input: &RgbaImage, ink_muted: Rgba, veil: Rgba, is_dark: bool) -> RgbaImage {
    process_with_radius(input, ink_muted, veil, is_dark, BOX_RADIUS)
}

pub(super) fn process_with_radius(
    input: &RgbaImage,
    ink_muted: Rgba,
    veil: Rgba,
    is_dark: bool,
    radius: usize,
) -> RgbaImage {
    let (in_w, in_h) = input.dimensions();
    if in_w == 0 || in_h == 0 {
        return RgbaImage::new(1, 1);
    }

    let (work_w, work_h) = fit_side(in_w, in_h, if radius == 0 { OUT_SIDE } else { WORK_SIDE });
    let (out_w, out_h) = fit_side(in_w, in_h, OUT_SIDE);

    let resized;
    let small = if (in_w, in_h) == (work_w, work_h) {
        input
    } else {
        resized = image::imageops::resize(input, work_w, work_h, FilterType::Triangle);
        &resized
    };

    let mut work = Vec::with_capacity((work_w as usize) * (work_h as usize));
    for pixel in small.pixels() {
        work.push([f32::from(pixel.0[0]), f32::from(pixel.0[1]), f32::from(pixel.0[2])]);
    }
    let radius_x = scaled_radius(work_w, radius);
    let radius_y = scaled_radius(work_h, radius);
    if radius_x > 0 || radius_y > 0 {
        let mut scratch = vec![[0.0_f32; 3]; work.len()];
        for _ in 0..BLUR_PASSES {
            for _ in 0..BOXES_PER_PASS {
                if radius_x > 0 {
                    box_blur_h(&work, &mut scratch, work_w as usize, work_h as usize, radius_x);
                    std::mem::swap(&mut work, &mut scratch);
                }
                if radius_y > 0 {
                    box_blur_v(&work, &mut scratch, work_w as usize, work_h as usize, radius_y);
                    std::mem::swap(&mut work, &mut scratch);
                }
            }
        }
    }
    let mut enlarged = if (work_w, work_h) == (out_w, out_h) {
        work
    } else {
        upscale_smooth(&work, work_w as usize, work_h as usize, out_w as usize, out_h as usize)
    };

    let ink_rgb = unpack_f32(ink_muted);
    let (veil_rgb, veil_a) = unpack_rgba_f32(veil);
    clamp_contrast(&mut enlarged, ink_rgb, veil_rgb, veil_a, is_dark);

    let mut out = RgbaImage::new(out_w, out_h);
    let w = out_w as usize;
    for y in 0..out_h as usize {
        for x in 0..w {
            let rgb = enlarged[y * w + x];
            let noise = dither(x as u32, y as u32);
            let r = (rgb[0] + noise).round().clamp(0.0, 255.0) as u8;
            let g = (rgb[1] + noise).round().clamp(0.0, 255.0) as u8;
            let b = (rgb[2] + noise).round().clamp(0.0, 255.0) as u8;
            out.put_pixel(x as u32, y as u32, image::Rgba([r, g, b, 255]));
        }
    }
    out
}

/// Scales `(width, height)` so its longer side equals `target`, preserving aspect ratio.
fn fit_side(width: u32, height: u32, target: u32) -> (u32, u32) {
    let long = width.max(height).max(1);
    let scale = f64::from(target) / f64::from(long);
    let w = (f64::from(width) * scale).round().max(1.0) as u32;
    let h = (f64::from(height) * scale).round().max(1.0) as u32;
    (w, h)
}

fn scaled_radius(side: u32, radius: usize) -> usize {
    if side <= 1 || radius == 0 {
        return 0;
    }
    let scaled = ((radius as f64 * side as f64) / WORK_SIDE as f64).round() as usize;
    scaled.max(1)
}

fn box_blur_h(src: &[[f32; 3]], dst: &mut [[f32; 3]], width: usize, height: usize, radius: usize) {
    let window = (radius * 2 + 1) as f64;
    let inv = 1.0 / window;
    let max_x = width.saturating_sub(1);
    for y in 0..height {
        let row = y * width;
        let first = src[row];
        let mut sum = [
            f64::from(first[0]) * (radius as f64 + 1.0),
            f64::from(first[1]) * (radius as f64 + 1.0),
            f64::from(first[2]) * (radius as f64 + 1.0),
        ];
        for k in 1..=radius {
            let p = src[row + k.min(max_x)];
            sum[0] += f64::from(p[0]);
            sum[1] += f64::from(p[1]);
            sum[2] += f64::from(p[2]);
        }
        for x in 0..width {
            dst[row + x] = [(sum[0] * inv) as f32, (sum[1] * inv) as f32, (sum[2] * inv) as f32];
            let left = (x as isize - radius as isize).clamp(0, max_x as isize) as usize;
            let right = (x + radius + 1).min(max_x);
            let p_out = src[row + left];
            let p_in = src[row + right];
            sum[0] += f64::from(p_in[0]) - f64::from(p_out[0]);
            sum[1] += f64::from(p_in[1]) - f64::from(p_out[1]);
            sum[2] += f64::from(p_in[2]) - f64::from(p_out[2]);
        }
    }
}

fn box_blur_v(src: &[[f32; 3]], dst: &mut [[f32; 3]], width: usize, height: usize, radius: usize) {
    let window = (radius * 2 + 1) as f64;
    let inv = 1.0 / window;
    let max_y = height.saturating_sub(1);
    for x in 0..width {
        let first = src[x];
        let mut sum = [
            f64::from(first[0]) * (radius as f64 + 1.0),
            f64::from(first[1]) * (radius as f64 + 1.0),
            f64::from(first[2]) * (radius as f64 + 1.0),
        ];
        for k in 1..=radius {
            let p = src[k.min(max_y) * width + x];
            sum[0] += f64::from(p[0]);
            sum[1] += f64::from(p[1]);
            sum[2] += f64::from(p[2]);
        }
        for y in 0..height {
            dst[y * width + x] = [(sum[0] * inv) as f32, (sum[1] * inv) as f32, (sum[2] * inv) as f32];
            let top = (y as isize - radius as isize).clamp(0, max_y as isize) as usize;
            let bottom = (y + radius + 1).min(max_y);
            let p_out = src[top * width + x];
            let p_in = src[bottom * width + x];
            sum[0] += f64::from(p_in[0]) - f64::from(p_out[0]);
            sum[1] += f64::from(p_in[1]) - f64::from(p_out[1]);
            sum[2] += f64::from(p_in[2]) - f64::from(p_out[2]);
        }
    }
}

/// Bilinear upscale directly in floating point so no 8-bit bands are created before dithering.
fn upscale_smooth(src: &[[f32; 3]], src_w: usize, src_h: usize, dst_w: usize, dst_h: usize) -> Vec<[f32; 3]> {
    let mut dst = vec![[0.0_f32; 3]; dst_w * dst_h];
    let scale_x = if dst_w > 1 {
        (src_w.saturating_sub(1)) as f32 / (dst_w - 1) as f32
    } else {
        0.0
    };
    let scale_y = if dst_h > 1 {
        (src_h.saturating_sub(1)) as f32 / (dst_h - 1) as f32
    } else {
        0.0
    };
    let max_x = src_w.saturating_sub(1);
    let max_y = src_h.saturating_sub(1);
    for y in 0..dst_h {
        let sy = y as f32 * scale_y;
        let y0 = (sy.floor() as usize).min(max_y);
        let y1 = (y0 + 1).min(max_y);
        let fy = sy - y0 as f32;
        for x in 0..dst_w {
            let sx = x as f32 * scale_x;
            let x0 = (sx.floor() as usize).min(max_x);
            let x1 = (x0 + 1).min(max_x);
            let fx = sx - x0 as f32;
            let p00 = src[y0 * src_w + x0];
            let p10 = src[y0 * src_w + x1];
            let p01 = src[y1 * src_w + x0];
            let p11 = src[y1 * src_w + x1];
            let top = lerp3(p00, p10, fx);
            let bot = lerp3(p01, p11, fx);
            dst[y * dst_w + x] = lerp3(top, bot, fy);
        }
    }
    dst
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Deterministic very fine noise in `[-DITHER_HALF, +DITHER_HALF]` to eliminate 8-bit banding.
pub(super) fn dither(x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    let unit = (h as f32) / (u32::MAX as f32);
    (unit * 2.0 - 1.0) * DITHER_HALF
}

fn clamp_contrast(pixels: &mut [[f32; 3]], ink_rgb: [f32; 3], veil_rgb: [f32; 3], veil_a: f32, is_dark: bool) {
    let ink_lum = relative_luminance(ink_rgb);
    let worst_at = |amount: f32| -> f32 {
        let mut worst = f32::INFINITY;
        for px in pixels.iter() {
            let adjusted = adjust_pixel(*px, amount, is_dark);
            let composited = over_veil(adjusted, veil_rgb, veil_a);
            let ratio = contrast_ratio(ink_lum, relative_luminance(composited));
            if ratio < worst {
                worst = ratio;
            }
        }
        worst
    };

    if worst_at(1.0) >= TARGET_CONTRAST {
        return;
    }

    // Binary search the largest `keep` in [0, 1] (1 = untouched, 0 = solid black in dark / solid white in light)
    // that keeps every pixel above the target contrast ratio under `veil`.
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if worst_at(mid) >= TARGET_CONTRAST {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let keep = lo;
    for px in pixels.iter_mut() {
        *px = adjust_pixel(*px, keep, is_dark);
    }
}

fn adjust_pixel(px: [f32; 3], keep: f32, is_dark: bool) -> [f32; 3] {
    if is_dark {
        [px[0] * keep, px[1] * keep, px[2] * keep]
    } else {
        let lift = 255.0 * (1.0 - keep);
        [px[0] * keep + lift, px[1] * keep + lift, px[2] * keep + lift]
    }
}

fn over_veil(bg: [f32; 3], fg: [f32; 3], alpha: f32) -> [f32; 3] {
    let inv = 1.0 - alpha;
    [
        fg[0] * alpha + bg[0] * inv,
        fg[1] * alpha + bg[1] * inv,
        fg[2] * alpha + bg[2] * inv,
    ]
}

fn unpack_f32(colour: Rgba) -> [f32; 3] {
    [
        f32::from((colour.0 >> 24) as u8),
        f32::from((colour.0 >> 16) as u8),
        f32::from((colour.0 >> 8) as u8),
    ]
}

fn unpack_rgba_f32(colour: Rgba) -> ([f32; 3], f32) {
    (unpack_f32(colour), f32::from(colour.0 as u8) / 255.0)
}

/// WCAG 2.1 relative luminance for an sRGB triple in `0..=255`.
pub fn relative_luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * srgb_to_linear(rgb[0] / 255.0)
        + 0.7152 * srgb_to_linear(rgb[1] / 255.0)
        + 0.0722 * srgb_to_linear(rgb[2] / 255.0)
}

fn srgb_to_linear(channel: f32) -> f32 {
    let c = channel.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// WCAG 2.1 contrast ratio between two relative luminances.
pub fn contrast_ratio(a: f32, b: f32) -> f32 {
    let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
    (hi + 0.05) / (lo + 0.05)
}

/// The lowest contrast ratio of `ink` against any pixel of `image` with `veil` drawn over it.
pub fn worst_contrast(image: &RgbaImage, ink: Rgba, veil: Rgba) -> f32 {
    let ink_lum = relative_luminance(unpack_f32(ink));
    let (veil_rgb, veil_a) = unpack_rgba_f32(veil);
    let mut worst = f32::INFINITY;
    for pixel in image.pixels() {
        let bg = [f32::from(pixel.0[0]), f32::from(pixel.0[1]), f32::from(pixel.0[2])];
        let composited = over_veil(bg, veil_rgb, veil_a);
        let ratio = contrast_ratio(ink_lum, relative_luminance(composited));
        if ratio < worst {
            worst = ratio;
        }
    }
    worst
}
