//! Colours of a cover.

pub mod album;
pub mod visualizer;

use std::collections::BTreeMap;

use au_contracts::theme::Rgba;
use material_colors::color::Rgb as MaterialRgb;
use material_colors::hct::Hct;
use material_colors::quantize::{Quantizer, QuantizerCelebi};

/// The seed used when nothing plays.
pub const BRAND_SEED: Rgb = Rgb::new(0xE9, 0xB4, 0x4C);

const GRID: u64 = 64;
const MAX_COLORS: usize = 24;
const MAX_SWATCHES: usize = 6;
const NEAR_BLACK_TONE: f64 = 8.0;
const NEAR_WHITE_TONE: f64 = 94.0;
const MIN_SHARE: f64 = 0.01;
const CHROMA_WEIGHT: f64 = 0.6;
const SHARE_WEIGHT: f64 = 0.4;

/// An opaque colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_u32(value: u32) -> Self {
        Self {
            r: (value >> 16) as u8,
            g: (value >> 8) as u8,
            b: value as u8,
        }
    }

    pub const fn to_u32(&self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | self.b as u32
    }
}

impl From<Rgb> for Rgba {
    fn from(colour: Rgb) -> Self {
        Rgba((colour.to_u32() << 8) | 0xff)
    }
}

pub(crate) fn to_material(colour: Rgb) -> MaterialRgb {
    MaterialRgb::new(colour.r, colour.g, colour.b)
}

pub(crate) fn from_material(colour: MaterialRgb) -> Rgb {
    Rgb::new(colour.red, colour.green, colour.blue)
}

/// The colours of a cover: the seed of its theme and its best swatches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub seed: Rgb,
    pub swatches: Vec<Rgb>,
}

impl Default for Palette {
    fn default() -> Self {
        brand_palette()
    }
}

fn brand_palette() -> Palette {
    Palette {
        seed: BRAND_SEED,
        swatches: vec![BRAND_SEED],
    }
}

#[derive(Clone, Copy)]
struct Swatch {
    rgb: Rgb,
    count: u32,
    chroma: f64,
    tone: f64,
}

/// Finds the seed and main swatches of an RGBA cover.
///
/// The image is sampled on a fixed grid so the result does not depend on its
/// resolution. Swatches close to white or black are left out while other
/// colours exist, so borders do not decide the theme. The rest are ranked by
/// how much of the cover they take and how colourful they are.
pub fn palette(rgba: &[u8], w: u32, h: u32) -> Palette {
    let w = w as usize;
    let h = h as usize;
    let Some(len) = w.checked_mul(h).and_then(|pixels| pixels.checked_mul(4)) else {
        return brand_palette();
    };
    if w == 0 || h == 0 || rgba.len() < len {
        return brand_palette();
    }

    let mut samples = Vec::with_capacity((GRID * GRID) as usize);
    for gy in 0..GRID {
        let y = ((2 * gy + 1) * h as u64 / (2 * GRID)) as usize;
        for gx in 0..GRID {
            let x = ((2 * gx + 1) * w as u64 / (2 * GRID)) as usize;
            let at = (y * w + x) * 4;
            if rgba[at + 3] < 16 {
                continue;
            }
            samples.push(MaterialRgb::new(rgba[at], rgba[at + 1], rgba[at + 2]));
        }
    }
    if samples.is_empty() {
        return brand_palette();
    }

    let quantized = QuantizerCelebi::quantize(&samples, MAX_COLORS);
    let total: u64 = quantized.color_to_count.values().map(|&count| u64::from(count)).sum();
    if total == 0 {
        return brand_palette();
    }
    let total = total as f64;
    // A cluster's centroid changes a little when the cover is resampled; its
    // most common exact colour stays the same.
    let mut sample_counts: BTreeMap<MaterialRgb, u32> = BTreeMap::new();
    for pixel in &samples {
        *sample_counts.entry(*pixel).or_insert(0) += 1;
    }
    let mut representatives: BTreeMap<MaterialRgb, (u32, MaterialRgb)> = BTreeMap::new();
    for (pixel, cluster) in &quantized.input_pixel_to_cluster_pixel {
        let count = sample_counts.get(pixel).copied().unwrap_or_default();
        let better = match representatives.get(cluster) {
            Some(&(best, best_pixel)) => count > best || (count == best && *pixel < best_pixel),
            None => true,
        };
        if better {
            representatives.insert(*cluster, (count, *pixel));
        }
    }
    let swatches: Vec<Swatch> = quantized
        .color_to_count
        .iter()
        .map(|(colour, &count)| {
            let representative = representatives.get(colour).map_or(*colour, |&(_, pixel)| pixel);
            let hct = Hct::new(representative);
            Swatch {
                rgb: from_material(representative),
                count,
                chroma: hct.get_chroma(),
                tone: hct.get_tone(),
            }
        })
        .collect();

    let middle = |swatch: &Swatch| swatch.tone > NEAR_BLACK_TONE && swatch.tone < NEAR_WHITE_TONE;
    let frequent = |swatch: &Swatch| f64::from(swatch.count) / total >= MIN_SHARE;
    let mut usable: Vec<Swatch> = swatches.iter().copied().filter(|s| middle(s) && frequent(s)).collect();
    if usable.is_empty() {
        usable = swatches.iter().copied().filter(middle).collect();
    }
    if usable.is_empty() {
        usable = swatches;
    }

    let usable_total: f64 = usable.iter().map(|s| f64::from(s.count)).sum::<f64>().max(1.0);
    let mut ranked: Vec<(f64, Swatch)> = usable
        .into_iter()
        .map(|swatch| {
            let share = f64::from(swatch.count) / usable_total;
            let chroma = (swatch.chroma / 100.0).clamp(0.0, 1.0);
            (CHROMA_WEIGHT * chroma + SHARE_WEIGHT * share, swatch)
        })
        .collect();
    ranked.sort_by(|(score_a, a), (score_b, b)| {
        score_b
            .total_cmp(score_a)
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.rgb.r.cmp(&b.rgb.r))
            .then_with(|| a.rgb.g.cmp(&b.rgb.g))
            .then_with(|| a.rgb.b.cmp(&b.rgb.b))
    });
    let swatches: Vec<Rgb> = ranked.iter().take(MAX_SWATCHES).map(|(_, swatch)| swatch.rgb).collect();
    let Some(&seed) = swatches.first() else {
        return brand_palette();
    };
    Palette { seed, swatches }
}
