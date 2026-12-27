//! Safe decoding of untrusted pictures.

use std::io::Cursor;

use au_contracts::error::{CoreError, ErrorCode};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};

/// Largest side a cover picture may have.
pub(super) const MAX_COVER_SIDE: u32 = 8192;
/// Most pixels one decode may allocate, in bytes.
pub(super) const MAX_DECODE_BYTES: u64 = 64 * 1024 * 1024;

/// A decoded picture in RGBA8, four bytes per pixel, rows one after another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decodes the first frame of a picture from untrusted bytes. A picture whose header is larger than `max_side`, or
/// which does not fit the memory limit, is refused before any pixels are read.
pub fn decode(bytes: &[u8], max_side: u32) -> Result<Rgba, CoreError> {
    let (decoder, orientation) = open_image(bytes, max_side)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| invalid("cover cannot be decoded"))?;
    image.apply_orientation(orientation);
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();
    let pixels = rgba.into_raw();
    Ok(Rgba { width, height, pixels })
}

/// A valid header is insufficient. A short response can still have intact dimensions.
pub(super) fn validate_image(bytes: &[u8], max_side: u32) -> Result<(), CoreError> {
    let (decoder, _) = open_image(bytes, max_side)?;
    DynamicImage::from_decoder(decoder)
        .map(|_| ())
        .map_err(|_| invalid("cover cannot be decoded"))
}

type Decoder<'a> = Box<dyn ImageDecoder + 'a>;

fn open_image<'a>(bytes: &'a [u8], max_side: u32) -> Result<(Decoder<'a>, Orientation), CoreError> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| invalid("cover is not a readable image"))?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP)
    ) {
        return Err(invalid("cover has an unsupported image format"));
    }
    let side = max_side.max(1);
    reader.limits(limits(side, MAX_DECODE_BYTES));
    let mut decoder: Decoder<'a> = Box::new(reader.into_decoder().map_err(|_| invalid("cover cannot be decoded"))?);
    let (width, height) = decoder.dimensions();
    if width == 0 || height == 0 || width > side || height > side {
        return Err(invalid("cover is too large"));
    }
    let total = decoder.total_bytes();
    if total > MAX_DECODE_BYTES {
        return Err(invalid("cover is too large"));
    }
    decoder
        .set_limits(limits(side, MAX_DECODE_BYTES.saturating_sub(total)))
        .map_err(|_| invalid("cover is too large"))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    Ok((decoder, orientation))
}

fn limits(max_side: u32, max_alloc: u64) -> Limits {
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(max_side);
    limits.max_image_height = Some(max_side);
    limits.max_alloc = Some(max_alloc);
    limits
}

/// Scales a decoded picture down to fit `side` and encodes it as JPEG at quality 85.
pub(super) fn encode_jpeg(image: Rgba, side: u32) -> Result<Vec<u8>, CoreError> {
    let Rgba { width, height, pixels } = image;
    if width == 0 || height == 0 {
        return Err(invalid("cover is empty"));
    }
    let buffer = RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "cover pixels do not match its size"))?;
    let side = f64::from(side.max(1));
    let scale = (side / f64::from(width)).min(side / f64::from(height)).min(1.0);
    let new_width = ((f64::from(width) * scale).round() as u32).max(1);
    let new_height = ((f64::from(height) * scale).round() as u32).max(1);
    let resized = if (new_width, new_height) == (width, height) {
        buffer
    } else {
        image::imageops::resize(&buffer, new_width, new_height, FilterType::Lanczos3)
    };
    let mut out = Vec::new();
    let encoder = JpegEncoder::new_with_quality(&mut out, 85);
    DynamicImage::ImageRgba8(resized)
        .write_with_encoder(encoder)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cover cannot be encoded"))?;
    Ok(out)
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}
