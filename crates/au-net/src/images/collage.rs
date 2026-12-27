//! Crop portraits to fill their tiles without stretching faces.

use au_contracts::error::{CoreError, ErrorCode};
use image::{
    DynamicImage, RgbaImage,
    imageops::{FilterType, replace},
};

use super::decode::{MAX_COVER_SIDE, Rgba, decode, encode_jpeg};

const SIDE: u32 = 512;
const HALF: u32 = SIDE / 2;

pub fn collage(pictures: &[Vec<u8>]) -> Result<Vec<u8>, CoreError> {
    if !(2..=4).contains(&pictures.len()) {
        return Err(CoreError::new(
            ErrorCode::InvalidInput,
            "a collage needs two to four portraits",
        ));
    }
    let mut output = RgbaImage::new(SIDE, SIDE);
    for (i, bytes) in pictures.iter().enumerate() {
        let Rgba { width, height, pixels } = decode(bytes, MAX_COVER_SIDE)?;
        let image = RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "invalid portrait"))?;
        let (x, y, h) = match (pictures.len(), i) {
            (2, 0) | (3, 0) => (0, 0, SIDE),
            (2, 1) => (HALF, 0, SIDE),
            (3, 1) => (HALF, 0, HALF),
            (3, 2) => (HALF, HALF, HALF),
            _ => ((i as u32 % 2) * HALF, (i as u32 / 2) * HALF, HALF),
        };
        // Crop before resizing. A long, thin image must not force a huge intermediate allocation.
        let w = width.min((height * HALF / h).max(1));
        let cut_h = height.min((width * h / HALF).max(1));
        let tile = DynamicImage::ImageRgba8(image)
            .crop_imm((width - w) / 2, (height - cut_h) / 2, w, cut_h)
            .resize_exact(HALF, h, FilterType::Triangle)
            .into_rgba8();
        replace(&mut output, &tile, i64::from(x), i64::from(y));
    }
    encode_jpeg(
        Rgba {
            width: SIDE,
            height: SIDE,
            pixels: output.into_raw(),
        },
        SIDE,
    )
}
