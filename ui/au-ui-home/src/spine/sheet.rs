//! Once the GPU has its own copy, retain the smaller representation for
//! device loss. Recovery must work even if the user moved the pack.
use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, ImageReader, RgbaImage};

use super::pack;

pub(super) type Page = (Sheet, [u32; 2], u32);

pub(super) struct Sheet {
    dimensions: (u32, u32),
    pixels: Option<RgbaImage>,
    backup: Option<Encoded>,
}

struct Encoded {
    bytes: Box<[u8]>,
    format: ImageFormat,
    pma: bool,
}

impl Encoded {
    fn decode(&self, remaining: usize) -> Option<(RgbaImage, [u32; 2], u32)> {
        let input = || Cursor::new(self.bytes.as_ref());
        let (mut image, size, stride) = match self.format {
            ImageFormat::Png => au_ui_kit::clip::atlas_page(input(), remaining)?,
            ImageFormat::WebP => {
                // WebP needs its full decode buffer, so check the dimensions first.
                let reader = || ImageReader::with_format(input(), ImageFormat::WebP);
                let (w, h) = reader().into_dimensions().ok()?;
                if w.max(h) > 8192 || w.min(h) == 0 || (w * h * 4) as usize > remaining {
                    return None;
                }
                let image = reader().decode().ok()?.into_rgba8();
                if image.dimensions() != (w, h) {
                    return None;
                }
                (image, [w, h], 1)
            }
            _ => return None,
        };
        if !self.pma {
            for pixel in image.pixels_mut() {
                let a = u16::from(pixel[3]);
                for c in &mut pixel.0[..3] {
                    *c = ((u16::from(*c) * a + 127) / 255) as u8;
                }
            }
        }
        Some((image, size, stride))
    }
}

impl From<RgbaImage> for Sheet {
    fn from(image: RgbaImage) -> Self {
        Self {
            dimensions: image.dimensions(),
            pixels: Some(image),
            backup: None,
        }
    }
}

impl Sheet {
    pub fn load(path: &Path, name: &str, remaining: usize, pma: bool) -> Option<Page> {
        let format = if pack::extension(Path::new(name), "webp") {
            ImageFormat::WebP
        } else {
            ImageFormat::Png
        };
        Self::decode(pack::read(path, 32 << 20)?, format, remaining, pma)
    }

    fn decode(bytes: Vec<u8>, format: ImageFormat, remaining: usize, pma: bool) -> Option<Page> {
        let source = Encoded {
            bytes: bytes.into_boxed_slice(),
            format,
            pma,
        };
        let (image, size, stride) = source.decode(remaining)?;
        let keep = source.bytes.len() < image.len();
        let mut sheet = Self::from(image);
        sheet.backup = keep.then_some(source);
        Some((sheet, size, stride))
    }

    pub fn dimensions(&self) -> (u32, u32) {
        self.dimensions
    }

    pub fn pixels(&self) -> Option<&RgbaImage> {
        self.pixels.as_ref()
    }

    pub fn uploaded(&mut self) {
        if self.backup.is_some() {
            self.pixels = None;
        }
    }

    #[cfg(test)]
    pub fn retained_bytes(&self) -> usize {
        self.pixels.as_ref().map_or(0, |p| p.len()) + self.backup.as_ref().map_or(0, |b| b.bytes.len())
    }

    pub fn restore_pixels(pages: &mut [Self]) -> Option<()> {
        for page in pages {
            page.use_cpu()?;
        }
        Some(())
    }

    pub fn use_cpu(&mut self) -> Option<()> {
        if self.pixels.is_none() {
            let (w, h) = self.dimensions;
            let (image, _, _) = self.backup.as_ref()?.decode((w * h * 4) as usize)?;
            self.pixels = Some(image);
        }
        self.backup = None;
        Some(())
    }
}

// The same effect map can be bundled under dozens of names. Share only
// identical layer files. Sampler wrap and material settings stay per slot.
pub(super) fn layer(sheets: &mut Vec<Sheet>, bytes: Vec<u8>, remaining: &mut usize) -> Option<(usize, [u32; 2])> {
    let id = match sheets.iter().position(|s| {
        s.backup
            .as_ref()
            .is_some_and(|b| b.pma && b.format == ImageFormat::WebP && b.bytes.as_ref() == bytes.as_slice())
    }) {
        Some(id) => id,
        None => {
            // The shader consumes the original channels, including straight alpha.
            let (sheet, _, _) = Sheet::decode(bytes, ImageFormat::WebP, *remaining, true)?;
            sheets.push(sheet);
            sheets.len() - 1
        }
    };
    let image = sheets[id].pixels()?;
    *remaining = remaining.checked_sub(image.len())?;
    Some((id, [image.width(), image.height()]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn encoded(format: ImageFormat, size: u32) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        RgbaImage::from_pixel(size, size, Rgba([200, 80, 40, 128]))
            .write_to(&mut out, format)
            .expect("encode");
        out.into_inner()
    }

    #[test]
    fn uploaded_pages_keep_uv_dimensions_and_restore_exact_pixels_on_device_loss() {
        for format in [ImageFormat::WebP, ImageFormat::Png] {
            for pma in [true, false] {
                let bytes = encoded(format, 128);
                let len = bytes.len();
                let (mut sheet, _, _) = Sheet::decode(bytes, format, 65536, pma).expect("decode");
                let before = sheet.pixels().expect("initial pixels").clone();
                assert_eq!(before.get_pixel(0, 0)[0], if pma { 200 } else { 100 });
                sheet.uploaded();
                assert!(sheet.pixels().is_none());
                assert_eq!(sheet.dimensions(), (128, 128));
                assert_eq!(sheet.backup.as_ref().expect("compressed fallback").bytes.len(), len);
                sheet.use_cpu().expect("recover without file access");
                assert_eq!(sheet.pixels(), Some(&before));
                assert!(sheet.backup.is_none());
            }
        }
    }

    #[test]
    fn identical_effect_files_share_one_page_without_bypassing_the_pack_limit() {
        let mut sheets = Vec::new();
        let bytes = encoded(ImageFormat::WebP, 128);
        let mut remaining = 2 * 65536;
        for _ in 0..2 {
            assert_eq!(layer(&mut sheets, bytes.clone(), &mut remaining), Some((0, [128, 128])));
        }
        assert_eq!(sheets.len(), 1);
        assert_eq!(remaining, 0);
        assert!(layer(&mut sheets, bytes, &mut remaining).is_none());
        let mut remaining = 64 * 64 * 4;
        assert_eq!(
            layer(&mut sheets, encoded(ImageFormat::WebP, 64), &mut remaining),
            Some((1, [64, 64]))
        );
        assert_eq!(sheets.len(), 2);
    }

    #[test]
    fn effects_never_reuse_an_atlas_page_with_modified_alpha() {
        let bytes = encoded(ImageFormat::WebP, 128);
        let (page, _, _) = Sheet::decode(bytes.clone(), ImageFormat::WebP, 65536, false).expect("decode");
        let mut pages = vec![page];
        let mut remaining = 65536;
        assert_eq!(layer(&mut pages, bytes, &mut remaining), Some((1, [128, 128])));
        assert_eq!(pages[1].pixels().unwrap().get_pixel(0, 0)[0], 200);
    }

    #[test]
    fn cpu_only_and_tiny_pages_keep_one_copy_and_obey_the_decode_budget() {
        for format in [ImageFormat::WebP, ImageFormat::Png] {
            assert!(Sheet::decode(encoded(format, 128), format, 65535, true).is_none());
            let (mut cpu, _, _) = Sheet::decode(encoded(format, 128), format, 65536, true).expect("decode");
            cpu.use_cpu().expect("no adapter");
            assert!(cpu.backup.is_none());
            assert!(cpu.pixels().is_some());
            let (mut tiny, _, _) = Sheet::decode(encoded(format, 1), format, 4, true).expect("tiny");
            tiny.uploaded();
            assert!(tiny.backup.is_none());
            assert!(tiny.pixels().is_some());
        }
    }
}
