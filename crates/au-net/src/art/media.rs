//! Validate the payload before publishing a path to it.

use std::io::Cursor;

use au_contracts::home::ArtProblem::{self, NotAnImage, TooLarge};
use image::{DynamicImage, ImageFormat, ImageReader, RgbaImage};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_PCM_F32LE, CODEC_ID_PCM_F64LE, CODEC_ID_PCM_S16LE, CODEC_ID_PCM_S24LE,
    CODEC_ID_PCM_S32LE, CODEC_ID_PCM_U8, CODEC_ID_VORBIS,
};
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;

use super::{IMAGE_BYTES, SOUND_BYTES, frames};
use crate::images;

pub(super) struct Media {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub moving: bool,
    pub alpha: bool,
    pub extension: &'static str,
}

pub(super) fn picture(bytes: Vec<u8>, side: u32) -> Result<Media, ArtProblem> {
    if bytes.len() as u64 > IMAGE_BYTES {
        return Err(TooLarge);
    }
    let format = image::guess_format(&bytes).map_err(|_| NotAnImage)?;
    let moving = frames::moving(&bytes, format)?;
    let extension = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::WebP => "webp",
        ImageFormat::Gif => "gif",
        _ => return Err(NotAnImage),
    };
    let limit = if moving { 2048 } else { 8192 };
    let (width, height) = ImageReader::with_format(Cursor::new(&bytes), format)
        .into_dimensions()
        .map_err(|_| NotAnImage)?;
    if width.max(height) > limit {
        return Err(TooLarge);
    }
    let images::Rgba { width, height, pixels } = images::decode(&bytes, limit).map_err(|error| {
        if error.message == "cover is too large" {
            TooLarge
        } else {
            NotAnImage
        }
    })?;
    let alpha = pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 255);
    if moving || width.max(height) <= side {
        return Ok(Media {
            bytes,
            width,
            height,
            moving,
            alpha,
            extension,
        });
    }
    let rgba = RgbaImage::from_raw(width, height, pixels).ok_or(NotAnImage)?;
    let scaled = DynamicImage::ImageRgba8(rgba).thumbnail(side, side);
    let mut encoded = Cursor::new(Vec::new());
    scaled
        .write_to(&mut encoded, ImageFormat::Png)
        .map_err(|_| NotAnImage)?;
    let bytes = encoded.into_inner();
    if bytes.len() as u64 > IMAGE_BYTES {
        return Err(TooLarge);
    }
    Ok(Media {
        bytes,
        width: scaled.width(),
        height: scaled.height(),
        moving,
        alpha,
        extension: "png",
    })
}

pub(super) fn sound(bytes: Vec<u8>) -> Result<Media, ArtProblem> {
    if bytes.len() as u64 > SOUND_BYTES {
        return Err(TooLarge);
    }
    let extension = sound_format(&bytes)?;
    Ok(Media {
        bytes,
        width: 0,
        height: 0,
        moving: false,
        alpha: false,
        extension,
    })
}

fn sound_format(bytes: &[u8]) -> Result<&'static str, ArtProblem> {
    let wave = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE");
    let ogg = bytes.starts_with(b"OggS");
    let mp3 =
        bytes.starts_with(b"ID3") || (bytes.first() == Some(&0xff) && bytes.get(1).is_some_and(|b| b & 0xe6 == 0xe2));
    if !wave && !ogg && !mp3 {
        return Err(NotAnImage);
    }
    let stream = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
    let mut reader = symphonia::default::get_probe()
        .probe(&Hint::new(), stream, Default::default(), Default::default())
        .map_err(|_| NotAnImage)?;
    let track = reader.default_track(TrackType::Audio).ok_or(NotAnImage)?;
    let params = track.codec_params.as_ref().and_then(|c| c.audio()).ok_or(NotAnImage)?;
    let ext = match params.codec {
        CODEC_ID_MP3 if mp3 => "mp3",
        CODEC_ID_OPUS if ogg => "opus",
        CODEC_ID_VORBIS if ogg => "ogg",
        CODEC_ID_PCM_U8 | CODEC_ID_PCM_S16LE | CODEC_ID_PCM_S24LE | CODEC_ID_PCM_S32LE | CODEC_ID_PCM_F32LE
        | CODEC_ID_PCM_F64LE
            if wave =>
        {
            "wav"
        }
        _ => return Err(NotAnImage),
    };
    // VBR files may have no duration or a forged summary. Count the actual packets, without decoding samples.
    let id = track.id;
    let base = track.time_base.ok_or(NotAnImage)?;
    let limit = 10 * u64::from(base.denom.get()) / u64::from(base.numer.get());
    let mut ticks = 0_u64;
    while let Some(packet) = reader.next_packet().map_err(|_| NotAnImage)? {
        if packet.track_id != id {
            return Err(NotAnImage);
        }
        ticks = ticks.saturating_add(packet.dur.get());
        if ticks > limit {
            return Err(TooLarge);
        }
    }
    if ticks == 0 {
        return Err(NotAnImage);
    }
    Ok(ext)
}
