//! Decoding, scaling and JPEG encoding of cover pictures.

use std::io::Cursor;

use au_contracts::error::{CoreError, ErrorCode};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};

/// Longest side of an embedded cover in pixels.
const MAX_SIDE: u32 = 1200;
/// Largest side accepted before scaling down.
const MAX_SOURCE_SIDE: u32 = 8192;
/// Most memory one decode may allocate.
const MAX_DECODE_BYTES: u64 = 64 * 1024 * 1024;
const JPEG_QUALITY: u8 = 85;

/// Turns cover bytes into a JPEG at most [`MAX_SIDE`] pixels on its longest side.
pub(super) fn cover_jpeg(bytes: &[u8]) -> Result<Vec<u8>, CoreError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| invalid("cover is not a readable image"))?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)
    ) {
        return Err(invalid("cover has an unsupported image format"));
    }
    reader.limits(limits(MAX_SOURCE_SIDE, MAX_DECODE_BYTES));
    let mut decoder = reader.into_decoder().map_err(|_| invalid("cover cannot be decoded"))?;
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || width > MAX_SOURCE_SIDE || height > MAX_SOURCE_SIDE {
        return Err(invalid("cover is too large"));
    }
    let total = decoder.total_bytes();
    if total > MAX_DECODE_BYTES {
        return Err(invalid("cover is too large"));
    }
    decoder
        .set_limits(limits(MAX_SOURCE_SIDE, MAX_DECODE_BYTES.saturating_sub(total)))
        .map_err(|_| invalid("cover is too large"))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| invalid("cover cannot be decoded"))?;
    image.apply_orientation(orientation);
    let buffer = image.into_rgba8();
    let (width, height) = buffer.dimensions();
    let side = f64::from(MAX_SIDE);
    let scale = (side / f64::from(width)).min(side / f64::from(height)).min(1.0);
    let new_width = ((f64::from(width) * scale).round() as u32).max(1);
    let new_height = ((f64::from(height) * scale).round() as u32).max(1);
    let resized: RgbaImage = if (new_width, new_height) == (width, height) {
        buffer
    } else {
        image::imageops::resize(&buffer, new_width, new_height, FilterType::Lanczos3)
    };
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(resized)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY))
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cover cannot be encoded"))?;
    Ok(out)
}

fn limits(max_side: u32, max_alloc: u64) -> Limits {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(max_side);
    limits.max_image_height = Some(max_side);
    limits.max_alloc = Some(max_alloc);
    limits
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}
