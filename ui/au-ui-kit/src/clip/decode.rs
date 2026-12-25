//! Stateful readers move between background jobs. image::Frames erases Send and, for
//! partial frames, keeps full source-sized canvases even when we only need a thumbnail.

use std::io::Cursor;
use std::sync::Arc;

use au_contracts::home::ArtProblem::{self, NotAnImage, TooLarge};
use gpui_kit::RenderImage;
use image::{Delay, Frame, ImageFormat, Pixel as _, Rgba, RgbaImage};
use png::{BlendOp, DisposeOp};

use super::budget::Permit;
use super::{Bytes, Size};

type Input = Cursor<Bytes>;
type Result<T> = std::result::Result<T, ArtProblem>;

enum Reader {
    Gif(Box<gif::Decoder<Input>>),
    Png(Box<png::Reader<Input>>),
    WebP(Box<image_webp::WebPDecoder<Input>>),
}

pub(super) struct Decoder {
    reader: Reader,
    source: Size,
    count: u32,
    // Reuse the scaled frame already in the queue instead of keeping another canvas.
    base: Option<Arc<RenderImage>>,
    clear: Option<Region>,
    // WebP composites internally, so charge its extra canvas too.
    pub canvas: Option<Permit>,
}

impl Decoder {
    pub fn new(bytes: Bytes) -> Result<Self> {
        let format = image::guess_format(&bytes).map_err(|_| NotAnImage)?;
        let input = Cursor::new(bytes);
        let (reader, source) = match format {
            ImageFormat::Gif => {
                let mut options = gif::DecodeOptions::new();
                options.set_color_output(gif::ColorOutput::RGBA);
                options.check_frame_consistency(true);
                let gif = options.read_info(input).map_err(|_| NotAnImage)?;
                let size = (gif.width().into(), gif.height().into());
                (Reader::Gif(Box::new(gif)), size)
            }
            ImageFormat::Png => {
                let mut png = png::Decoder::new(input);
                png.set_transformations(png::Transformations::normalize_to_color8());
                png.set_ignore_text_chunk(true);
                png.set_ignore_iccp_chunk(true);
                let png = png.read_info().map_err(|_| NotAnImage)?;
                let info = png.info();
                let size = (info.width, info.height);
                if info.animation_control.ok_or(NotAnImage)?.num_frames > 600 {
                    return Err(TooLarge);
                }
                (Reader::Png(Box::new(png)), size)
            }
            ImageFormat::WebP => {
                let mut webp = image_webp::WebPDecoder::new(input).map_err(|_| NotAnImage)?;
                if !webp.is_animated() {
                    return Err(NotAnImage);
                }
                if webp.num_frames() > 600 {
                    return Err(TooLarge);
                }
                let size = webp.dimensions();
                webp.set_background_color([0; 4]).map_err(|_| NotAnImage)?;
                (Reader::WebP(Box::new(webp)), size)
            }
            _ => return Err(NotAnImage),
        };
        if source.0.max(source.1) > 2048 {
            return Err(TooLarge);
        }
        if source.0.min(source.1) == 0 {
            return Err(NotAnImage);
        }
        Ok(Self {
            reader,
            source,
            count: 0,
            base: None,
            clear: None,
            canvas: None,
        })
    }

    pub fn canvas_bytes(&self) -> usize {
        if matches!(self.reader, Reader::WebP(_)) && self.canvas.is_none() {
            (self.source.0 * self.source.1 * 4) as usize
        } else {
            0
        }
    }

    pub fn next(&mut self, size: Size) -> Result<Option<Arc<RenderImage>>> {
        let part = match &mut self.reader {
            Reader::Gif(reader) => gif_part(reader)?,
            Reader::Png(reader) => png_part(reader, self.count)?,
            Reader::WebP(reader) => webp_part(reader, self.count)?,
        };
        let Some(part) = part else {
            return if self.count > 0 { Ok(None) } else { Err(NotAnImage) };
        };
        self.count += 1;
        if self.count > 600 {
            return Err(TooLarge);
        }
        let region = part.region.scale(self.source, size);
        let dispose = part.dispose;
        let delay = if part.delay.numer_denom_ms().0 == 0 {
            Delay::from_numer_denom_ms(100, 1)
        } else {
            part.delay
        };
        let pixels = part.draw(self.source, size, self.base.as_deref(), self.clear)?;
        let image = Arc::new(RenderImage::new([Frame::from_parts(pixels, 0, 0, delay)]));
        if dispose != DisposeOp::Previous && !matches!(self.reader, Reader::WebP(_)) {
            self.base = Some(image.clone());
            self.clear = (dispose == DisposeOp::Background).then_some(region);
        }
        Ok(Some(image))
    }
}

#[derive(Clone, Copy)]
struct Region {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Region {
    fn scale(self, from: Size, to: Size) -> Self {
        // Inverse of floor(destination * source / target) in draw. Adjacent patches
        // therefore meet exactly, even if one of them becomes less than a pixel wide.
        let x = (self.x * to.0).div_ceil(from.0);
        let y = (self.y * to.1).div_ceil(from.1);
        Self {
            x,
            y,
            w: ((self.x + self.w) * to.0).div_ceil(from.0) - x,
            h: ((self.y + self.h) * to.1).div_ceil(from.1) - y,
        }
    }
}

struct Part {
    region: Region,
    pixels: Vec<u8>,
    stride: usize,
    channels: usize,
    delay: Delay,
    blend: BlendOp,
    dispose: DisposeOp,
}

impl Part {
    fn draw(self, source: Size, size: Size, base: Option<&RenderImage>, clear: Option<Region>) -> Result<RgbaImage> {
        // Full RGBA frames can become the output buffer directly. In particular,
        // avoid copying an entire WebP canvas just to swap its colour channels.
        if self.channels == 4 && source == size && (self.region.w, self.region.h) == size {
            let mut pixels = self.pixels;
            let previous = base
                .and_then(|image| image.as_bytes(0))
                .map(|data| data.as_chunks::<4>().0);
            for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                pixel.swap(0, 2);
                if self.blend == BlendOp::Over && pixel[3] < 255 {
                    let cleared = clear.is_some_and(|r| {
                        let x = i as u32 % size.0;
                        let y = i as u32 / size.0;
                        (r.x..r.x + r.w).contains(&x) && (r.y..r.y + r.h).contains(&y)
                    });
                    let mut under = Rgba(previous.filter(|_| !cleared).map_or([0; 4], |data| data[i]));
                    under.blend(&Rgba(*pixel));
                    *pixel = under.0;
                }
            }
            return RgbaImage::from_raw(size.0, size.1, pixels).ok_or(NotAnImage);
        }
        let area = self.region.scale(source, size);
        let (w, h) = size;
        let mut out = if let Some(data) = base.and_then(|image| image.as_bytes(0)) {
            RgbaImage::from_raw(w, h, data.to_vec()).ok_or(NotAnImage)?
        } else {
            RgbaImage::new(w, h)
        };
        if let Some(r) = clear {
            for y in r.y..r.y + r.h {
                let start = ((y * w + r.x) * 4) as usize;
                let bytes: &mut [u8] = &mut out;
                bytes[start..start + (r.w * 4) as usize].fill(0);
            }
        }
        for y in area.y..area.y + area.h {
            let row = (y * source.1 / h - self.region.y) as usize * self.stride;
            for x in area.x..area.x + area.w {
                let i = row + (x * source.0 / w - self.region.x) as usize * self.channels;
                let pixel = match *self.pixels.get(i..i + self.channels).ok_or(NotAnImage)? {
                    [v] => Rgba([v, v, v, 255]),
                    [v, a] => Rgba([v, v, v, a]),
                    [r, g, b] => Rgba([b, g, r, 255]),
                    [r, g, b, a] => Rgba([b, g, r, a]),
                    _ => return Err(NotAnImage),
                };
                if self.blend == BlendOp::Source {
                    out.put_pixel(x, y, pixel);
                } else {
                    out.get_pixel_mut(x, y).blend(&pixel);
                }
            }
        }
        Ok(out)
    }
}

fn gif_part(reader: &mut gif::Decoder<Input>) -> Result<Option<Part>> {
    let Some(frame) = reader.next_frame_info().map_err(|_| NotAnImage)? else {
        return Ok(None);
    };
    let region = Region {
        x: frame.left.into(),
        y: frame.top.into(),
        w: frame.width.into(),
        h: frame.height.into(),
    };
    let dispose = match frame.dispose {
        gif::DisposalMethod::Previous => DisposeOp::Previous,
        gif::DisposalMethod::Background => DisposeOp::Background,
        _ => DisposeOp::None,
    };
    let delay = Delay::from_numer_denom_ms(u32::from(frame.delay) * 10, 1);
    let mut pixels = vec![0; reader.buffer_size()];
    reader.read_into_buffer(&mut pixels).map_err(|_| NotAnImage)?;
    Ok(Some(Part {
        region,
        pixels,
        stride: region.w as usize * 4,
        channels: 4,
        delay,
        blend: BlendOp::Over,
        dispose,
    }))
}

fn png_part(reader: &mut png::Reader<Input>, count: u32) -> Result<Option<Part>> {
    if count == reader.info().animation_control.ok_or(NotAnImage)?.num_frames {
        return Ok(None);
    }
    let mut pixels = vec![0; reader.output_buffer_size().ok_or(TooLarge)?];
    // The default PNG image need not participate in the animation.
    if count == 0 && reader.info().frame_control.is_none() {
        reader.next_frame(&mut pixels).map_err(|_| NotAnImage)?;
    }
    let info = reader.next_frame(&mut pixels).map_err(|_| NotAnImage)?;
    let control = reader.info().frame_control.ok_or(NotAnImage)?;
    let den = if control.delay_den == 0 { 100 } else { control.delay_den };
    let channels = info.color_type.samples();
    let stride = if reader.info().interlaced {
        reader.info().width as usize * channels
    } else {
        info.line_size
    };
    Ok(Some(Part {
        region: Region {
            x: control.x_offset,
            y: control.y_offset,
            w: info.width,
            h: info.height,
        },
        pixels,
        stride,
        channels,
        delay: Delay::from_numer_denom_ms(u32::from(control.delay_num) * 1000, den.into()),
        blend: control.blend_op,
        dispose: control.dispose_op,
    }))
}

fn webp_part(reader: &mut image_webp::WebPDecoder<Input>, count: u32) -> Result<Option<Part>> {
    if count == reader.num_frames() {
        return Ok(None);
    }
    let (w, h) = reader.dimensions();
    let channels = if reader.has_alpha() { 4 } else { 3 };
    let mut pixels = vec![0; reader.output_buffer_size().ok_or(TooLarge)?];
    let ms = reader.read_frame(&mut pixels).map_err(|_| NotAnImage)?;
    Ok(Some(Part {
        region: Region { x: 0, y: 0, w, h },
        pixels,
        stride: w as usize * channels,
        channels,
        delay: Delay::from_numer_denom_ms(ms, 1),
        blend: BlendOp::Source,
        dispose: DisposeOp::None,
    }))
}
