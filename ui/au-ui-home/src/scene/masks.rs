//! GPUI can animate an alpha mask, but a colour photograph has no timed
//! transform. Split each pixel between the corners of its RGB tetrahedron.
//! Compositing the masks in order recovers both its colour and its opacity.

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ExtendedColorType, ImageEncoder as _, RgbaImage, codecs::png::PngEncoder, imageops};

const COLOURS: [u32; 8] = [0, 0xff0000, 0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xffffff];

fn masks([r, g, b, a]: [u8; 4]) -> [u8; 8] {
    let mut channels = [(r, 1), (g, 2), (b, 4)];
    channels.sort_unstable();
    let [(low, _), (mid, second), (high, first)] = channels;
    let mut weights = [0; 8];
    weights[0] = 255 - high;
    weights[first] = high - mid;
    weights[first | second] = mid - low;
    weights[7] = low;
    // Each successive coat covers part of the previous coats. Divide its
    // desired final weight by the fraction still visible through later ones.
    let mut visible = 255 * u32::from(255 - a);
    weights.map(|weight| {
        let part = u32::from(weight) * u32::from(a);
        visible += part;
        ((part * 255 + visible / 2) / visible.max(1)) as u8
    })
}

pub(super) struct Mask {
    pub color: u32,
    pub data: String,
}

pub(super) fn separate(input: &RgbaImage) -> Option<Vec<Mask>> {
    let (w, h) = input.dimensions();
    let ratio = (1024. / w.max(h) as f32).min(1.);
    let (w, h) = (
        (w as f32 * ratio).round().max(1.) as u32,
        (h as f32 * ratio).round().max(1.) as u32,
    );
    let small;
    let source = if ratio < 1. {
        small = imageops::thumbnail(input, w, h);
        &small
    } else {
        input
    };
    let mut planes = COLOURS.map(|_| Vec::with_capacity((w * h * 2) as usize));
    for pixel in source.pixels() {
        for (plane, opacity) in planes.iter_mut().zip(masks(pixel.0)) {
            plane.extend_from_slice(&[0, opacity]);
        }
    }
    let mut layers = Vec::new();
    for (plane, color) in planes.into_iter().zip(COLOURS) {
        if plane.iter().all(|&v| v == 0) {
            continue;
        }
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(&plane, w, h, ExtendedColorType::La8)
            .ok()?;
        let png = STANDARD.encode(bytes);
        let data = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 {w} {h}"><image width="{w}" height="{h}" xlink:href="data:image/png;base64,{png}"/></svg>"#
        );
        layers.push(Mask { color, data });
    }
    Some(layers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_and_alpha_survive_compositing() {
        for pixel in [
            [39, 85, 56, 219],
            [1, 250, 190, 255],
            [200, 80, 23, 128],
            [0; 4],
            [255; 4],
        ] {
            let mut result = [0_f32; 4];
            for (mask, color) in masks(pixel).into_iter().zip(COLOURS) {
                let a = f32::from(mask) / 255.;
                let [_, r, g, b] = color.to_be_bytes();
                for (v, c) in result.iter_mut().zip([r, g, b, 255]) {
                    *v = *v * (1. - a) + f32::from(c) * a;
                }
            }
            for (v, c) in result[..3].iter().zip(pixel) {
                assert!((*v - f32::from(c) * f32::from(pixel[3]) / 255.).abs() < 2.);
            }
            assert!((result[3] - f32::from(pixel[3])).abs() < 2.);
        }
    }
}
