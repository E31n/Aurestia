//! A large texture sheet must not require a full-size decoded canvas just
//! to display a much smaller character. Keep at most a 2048-pixel long edge.

use std::io::{BufRead, Seek};

use image::{Rgba, RgbaImage};

/// Returns straight-through PNG channels (the atlas supplies the alpha
/// convention), the original dimensions and the source pixel stride.
pub fn atlas_page(input: impl BufRead + Seek, remaining: usize) -> Option<(RgbaImage, [u32; 2], u32)> {
    let mut decoder = png::Decoder::new(input);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if info.interlaced || info.animation_control.is_some() || w.max(h) > 8192 || w.min(h) == 0 {
        return None;
    }
    let stride = w.max(h).div_ceil(2048);
    let (width, height) = (w.div_ceil(stride), h.div_ceil(stride));
    if (width * height * 4) as usize > remaining {
        return None;
    }
    let channels = reader.output_color_type().0.samples();
    let mut image = RgbaImage::new(width, height);
    for y in 0..h {
        let row = reader.next_row().ok()??;
        if !y.is_multiple_of(stride) {
            continue;
        }
        for (x, p) in row.data().chunks_exact(channels).step_by(stride as usize).enumerate() {
            let pixel = match *p {
                [v] => [v, v, v, 255],
                [v, a] => [v, v, v, a],
                [r, g, b] => [r, g, b, 255],
                [r, g, b, a] => [r, g, b, a],
                _ => return None,
            };
            image.put_pixel(x as u32, y / stride, Rgba(pixel));
        }
    }
    reader.finish().ok()?;
    Some((image, [w, h], stride))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn a_four_k_sheet_is_read_at_half_resolution_within_budget() {
        let mut bytes = Cursor::new(Vec::new());
        RgbaImage::from_fn(4096, 4, |x, y| Rgba([x as u8, y as u8, 11, 128]))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .expect("PNG");
        let input = || Cursor::new(bytes.get_ref().as_slice());
        assert!(atlas_page(input(), 16383).is_none());
        let (image, size, step) = atlas_page(input(), 16384).expect("sheet");
        assert_eq!((size, step), ([4096, 4], 2));
        assert_eq!(image.dimensions(), (2048, 2));
        assert_eq!(image.get_pixel(10, 1).0, [20, 2, 11, 128]);
    }
}
