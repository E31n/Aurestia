//! Bound animation work before the first decode. Walk container records, never scan compressed data for markers.

use au_contracts::home::ArtProblem::{self, NotAnImage, TooLarge};
use image::ImageFormat;

type Result<T> = std::result::Result<T, ArtProblem>;
const SIDE: u32 = 2048;
const FRAMES: u32 = 600;

pub(super) fn moving(bytes: &[u8], format: ImageFormat) -> Result<bool> {
    match format {
        ImageFormat::Gif => gif(bytes),
        ImageFormat::Png => png(bytes),
        ImageFormat::WebP => webp(bytes),
        ImageFormat::Jpeg => Ok(false),
        _ => Err(NotAnImage),
    }
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (part, tail) = input.split_at_checked(len).ok_or(NotAnImage)?;
    *input = tail;
    Ok(part)
}

fn read<const N: usize>(data: &[u8], start: usize) -> Result<[u8; N]> {
    data.get(start..start + N)
        .ok_or(NotAnImage)?
        .try_into()
        .map_err(|_| NotAnImage)
}

fn be(data: &[u8], start: usize) -> Result<u32> {
    Ok(u32::from_be_bytes(read(data, start)?))
}

fn le(data: &[u8], start: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(read(data, start)?))
}

fn short(data: &[u8], start: usize) -> Result<u32> {
    Ok(u16::from_le_bytes(read(data, start)?).into())
}

fn triple(data: &[u8], start: usize) -> Result<u32> {
    let [a, b, c] = read(data, start)?;
    Ok(u32::from_le_bytes([a, b, c, 0]))
}

fn bounds(canvas: (u32, u32), x: u32, y: u32, w: u32, h: u32) -> Result<()> {
    if w.max(h) > SIDE || canvas.0.max(canvas.1) > SIDE {
        return Err(TooLarge);
    }
    if w == 0 || h == 0 || x.saturating_add(w) > canvas.0 || y.saturating_add(h) > canvas.1 {
        return Err(NotAnImage);
    }
    Ok(())
}

fn png(mut data: &[u8]) -> Result<bool> {
    let header = take(&mut data, 33)?;
    let canvas = (be(header, 16)?, be(header, 20)?);
    if canvas.0.max(canvas.1) > 8192 {
        return Err(TooLarge);
    }
    let mut declared = None;
    let mut frames = 0;
    let mut sequence = 0;
    let mut pixels = false;
    let mut frame_data = false;
    loop {
        let header = take(&mut data, 8)?;
        let chunk = take(&mut data, be(header, 0)? as usize)?;
        take(&mut data, 4)?; // CRC
        match &header[4..] {
            b"acTL" => {
                let count = be(chunk, 0)?;
                if count > FRAMES {
                    return Err(TooLarge);
                }
                if chunk.len() != 8 || count == 0 || declared.replace(count).is_some() || pixels {
                    return Err(NotAnImage);
                }
            }
            b"fcTL" => {
                frames += 1;
                if frames > FRAMES {
                    return Err(TooLarge);
                }
                if declared.is_none() || chunk.len() != 26 || be(chunk, 0)? != sequence || (frames > 1 && !frame_data) {
                    return Err(NotAnImage);
                }
                sequence += 1;
                frame_data = false;
                bounds(canvas, be(chunk, 12)?, be(chunk, 16)?, be(chunk, 4)?, be(chunk, 8)?)?;
            }
            b"IDAT" => {
                pixels = true;
                frame_data = true;
            }
            b"fdAT" => {
                if frames == 0 || !pixels || be(chunk, 0)? != sequence || chunk.len() <= 4 {
                    return Err(NotAnImage);
                }
                sequence += 1;
                frame_data = true;
            }
            b"IEND" => {
                if !data.is_empty() || !frame_data || declared.unwrap_or(0) != frames {
                    return Err(NotAnImage);
                }
                return Ok(frames > 0);
            }
            _ => {}
        }
    }
}

fn palette(data: &mut &[u8], flags: u8) -> Result<()> {
    if flags & 128 != 0 {
        take(data, 6 << (flags & 7))?;
    }
    Ok(())
}

fn gif(mut data: &[u8]) -> Result<bool> {
    let header = take(&mut data, 13)?;
    let canvas = (short(header, 6)?, short(header, 8)?);
    palette(&mut data, header[10])?;
    let mut frames = 0;
    loop {
        match take(&mut data, 1)?[0] {
            0x3b if frames > 0 && data.is_empty() => return Ok(frames > 1),
            0x21 => {
                take(&mut data, 1)?;
            }
            0x2c => {
                frames += 1;
                if frames > FRAMES {
                    return Err(TooLarge);
                }
                let desc = take(&mut data, 9)?;
                let (w, h) = (short(desc, 4)?, short(desc, 6)?);
                let (x, y) = (short(desc, 0)?, short(desc, 2)?);
                if frames > 1 {
                    bounds(canvas, x, y, w, h)?;
                } else if w.max(h).max(canvas.0).max(canvas.1) > 8192 {
                    return Err(TooLarge);
                } else if x + w > canvas.0 || y + h > canvas.1 {
                    return Err(NotAnImage);
                }
                palette(&mut data, desc[8])?;
                take(&mut data, 1)?; // LZW code size
            }
            _ => return Err(NotAnImage),
        }
        loop {
            let size = take(&mut data, 1)?[0];
            if size == 0 {
                break;
            }
            take(&mut data, size.into())?;
        }
    }
}

fn riff<'a>(data: &mut &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
    let header = take(data, 8)?;
    let len = le(header, 4)? as usize;
    let chunk = take(data, len)?;
    take(data, len & 1)?;
    Ok((&header[..4], chunk))
}

fn webp(mut data: &[u8]) -> Result<bool> {
    let header = take(&mut data, 12)?;
    if le(header, 4)? as u64 != data.len() as u64 + 4 {
        return Err(NotAnImage);
    }
    let mut canvas = None;
    let mut animated = false;
    let mut frames = 0;
    while !data.is_empty() {
        let (kind, chunk) = riff(&mut data)?;
        match kind {
            b"VP8X" => {
                if canvas.is_some() || chunk.len() != 10 {
                    return Err(NotAnImage);
                }
                let size = (triple(chunk, 4)? + 1, triple(chunk, 7)? + 1);
                if size.0.max(size.1) > 8192 {
                    return Err(TooLarge);
                }
                canvas = Some(size);
                animated = chunk[0] & 2 != 0;
            }
            b"ANMF" => {
                frames += 1;
                if frames > FRAMES {
                    return Err(TooLarge);
                }
                let (w, h) = (triple(chunk, 6)? + 1, triple(chunk, 9)? + 1);
                bounds(
                    canvas.ok_or(NotAnImage)?,
                    triple(chunk, 0)? * 2,
                    triple(chunk, 3)? * 2,
                    w,
                    h,
                )?;
                let mut payload = chunk.get(16..).ok_or(NotAnImage)?;
                let mut record = riff(&mut payload)?;
                if record.0 == b"ALPH" {
                    record = riff(&mut payload)?;
                }
                if !payload.is_empty() || bitstream(record.0, record.1)? != (w, h) {
                    return Err(NotAnImage);
                }
            }
            b"VP8L" | b"VP8 " => {
                let (w, h) = bitstream(kind, chunk)?;
                if w.max(h) > 8192 {
                    return Err(TooLarge);
                }
                if animated || canvas.is_some_and(|c| c != (w, h)) {
                    return Err(NotAnImage);
                }
            }
            _ => {}
        }
    }
    if animated != (frames != 0) {
        return Err(NotAnImage);
    }
    Ok(animated)
}

fn bitstream(kind: &[u8], bytes: &[u8]) -> Result<(u32, u32)> {
    match kind {
        b"VP8L" if bytes.first() == Some(&0x2f) => {
            let size = le(bytes, 1)?;
            Ok(((size & 0x3fff) + 1, ((size >> 14) & 0x3fff) + 1))
        }
        b"VP8 " if bytes.get(3..6) == Some(&[0x9d, 1, 0x2a]) => {
            Ok((short(bytes, 6)? & 0x3fff, short(bytes, 8)? & 0x3fff))
        }
        _ => Err(NotAnImage),
    }
}
