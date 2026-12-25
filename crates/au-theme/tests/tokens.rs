#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use au_contracts::theme::{Rgba, ThemeTokens};
use au_theme::palette::{BRAND_SEED, Rgb, palette};
use au_theme::tokens::{NEUTRAL_SEED, ResolvedMode, contrast_ratio, ensure_contrast, tokens};
use image::RgbaImage;
use image::imageops::FilterType;

const MODES: [ResolvedMode; 3] = [ResolvedMode::Light, ResolvedMode::Dark, ResolvedMode::Amoled];

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16_777_216.0
    }

    fn range(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.unit()
    }

    fn byte(&mut self) -> u8 {
        (self.next() >> 56) as u8
    }
}

fn channel(colour: Rgba) -> Rgb {
    Rgb::from_u32(colour.0 >> 8)
}

fn spread(colour: Rgb) -> u8 {
    colour.r.max(colour.g).max(colour.b) - colour.r.min(colour.g).min(colour.b)
}

fn hsv(hue: f32, saturation: f32, value: f32) -> [u8; 3] {
    let sector = hue.rem_euclid(360.0) / 60.0;
    let chroma = value * saturation;
    let second = chroma * (1.0 - (sector % 2.0 - 1.0).abs());
    let base = value - chroma;
    let (r, g, b) = match sector as u32 {
        0 => (chroma, second, 0.0),
        1 => (second, chroma, 0.0),
        2 => (0.0, chroma, second),
        3 => (0.0, second, chroma),
        4 => (second, 0.0, chroma),
        _ => (chroma, 0.0, second),
    };
    [
        ((r + base) * 255.0).round() as u8,
        ((g + base) * 255.0).round() as u8,
        ((b + base) * 255.0).round() as u8,
    ]
}

fn mix(first: [u8; 3], second: [u8; 3], amount: f32) -> [u8; 3] {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    [
        blend(first[0], second[0]),
        blend(first[1], second[1]),
        blend(first[2], second[2]),
    ]
}

fn cover(seed: u64, size: u32) -> Vec<u8> {
    let mut rng = Rng::new(seed);
    let base_hue = rng.range(0.0, 360.0);
    let alt_hue = base_hue + rng.range(20.0, 60.0);
    let accent_hue = base_hue + rng.range(110.0, 250.0);
    let bright = rng.unit() < 0.35;
    let (top, bottom) = if bright {
        (rng.range(0.78, 0.95), rng.range(0.55, 0.78))
    } else {
        (rng.range(0.10, 0.26), rng.range(0.26, 0.48))
    };
    let background0 = hsv(base_hue, rng.range(0.14, 0.28), top);
    let background1 = hsv(alt_hue, rng.range(0.16, 0.30), bottom);
    let accent = hsv(accent_hue, rng.range(0.82, 0.98), rng.range(0.72, 0.98));
    let shade = hsv(accent_hue + 30.0, rng.range(0.40, 0.62), rng.range(0.18, 0.38));
    let center_x = rng.range(0.30, 0.70);
    let center_y = rng.range(0.30, 0.70);
    let radius = rng.range(0.27, 0.36);
    let angle = rng.range(0.0, std::f32::consts::TAU);
    let horizon = rng.range(0.74, 0.90);
    let ring = rng.unit() < 0.55;
    let frame = if rng.unit() < 0.3 {
        if rng.unit() < 0.5 {
            Some([244, 244, 244])
        } else {
            Some([12, 12, 12])
        }
    } else {
        None
    };
    let (sin_a, cos_a) = angle.sin_cos();
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let scale = size as f32;
    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) / scale;
            let fy = (y as f32 + 0.5) / scale;
            let gradient = ((fx - 0.5) * cos_a + (fy - 0.5) * sin_a + 0.5).clamp(0.0, 1.0);
            let border = !(0.035..=0.965).contains(&fx) || !(0.035..=0.965).contains(&fy);
            let pixel = match (border, frame) {
                (true, Some(colour)) => colour,
                _ => {
                    let mut colour = mix(background0, background1, gradient);
                    if fy > horizon + 0.035 * (fx * 10.0 + angle).sin() {
                        colour = mix(colour, shade, 0.85);
                    }
                    let dx = fx - center_x;
                    let dy = fy - center_y;
                    let distance = (dx * dx + dy * dy).sqrt();
                    if distance < radius {
                        colour = accent;
                    } else if ring && distance < radius + 0.03 {
                        colour = mix(colour, accent, 0.65);
                    }
                    colour
                }
            };
            let at = ((y * size + x) * 4) as usize;
            pixels[at] = pixel[0];
            pixels[at + 1] = pixel[1];
            pixels[at + 2] = pixel[2];
            pixels[at + 3] = 255;
        }
    }
    pixels
}

fn grey_cover(size: u32) -> Vec<u8> {
    let mut pixels = vec![0u8; (size * size * 4) as usize];
    let scale = size as f32;
    for y in 0..size {
        for x in 0..size {
            let fx = (x as f32 + 0.5) / scale;
            let fy = (y as f32 + 0.5) / scale;
            let border = !(0.06..=0.94).contains(&fx) || !(0.06..=0.94).contains(&fy);
            let dx = fx - 0.5;
            let dy = fy - 0.5;
            let distance = (dx * dx + dy * dy).sqrt();
            let level: u8 = if border {
                248
            } else if distance < 0.18 {
                18
            } else if distance < 0.26 {
                226
            } else {
                let wave = (0.5 + 0.5 * ((fx + fy) * std::f32::consts::PI).sin()) * 130.0;
                (70.0 + wave) as u8
            };
            let at = ((y * size + x) * 4) as usize;
            pixels[at] = level;
            pixels[at + 1] = level;
            pixels[at + 2] = level;
            pixels[at + 3] = 255;
        }
    }
    pixels
}

fn fill_rect(buffer: &mut [u8], width: usize, x: usize, y: usize, w: usize, h: usize, colour: Rgba) {
    let r = (colour.0 >> 24) as u8;
    let g = (colour.0 >> 16) as u8;
    let b = (colour.0 >> 8) as u8;
    let a = colour.0 as u8;
    for row in y..y + h {
        for col in x..x + w {
            let at = (row * width + col) * 4;
            buffer[at] = r;
            buffer[at + 1] = g;
            buffer[at + 2] = b;
            buffer[at + 3] = a;
        }
    }
}

fn blit(destination: &mut [u8], width: usize, x: usize, y: usize, source: &[u8], source_width: usize) {
    for row in 0..source.len() / (source_width * 4) {
        let from = row * source_width * 4;
        let to = ((y + row) * width + x) * 4;
        destination[to..to + source_width * 4].copy_from_slice(&source[from..from + source_width * 4]);
    }
}

fn assert_readable(seed: Rgb, mode: ResolvedMode, contrast: u8) {
    let theme = tokens(seed, mode, contrast);
    let checks = [
        ("ink on surface", theme.ink, theme.surface, 4.5),
        ("ink on background", theme.ink, theme.background, 4.5),
        ("ink on surfaceRaised", theme.ink, theme.surface_raised, 4.5),
        ("inkMuted on surface", theme.ink_muted, theme.surface, 4.5),
        ("inkMuted on background", theme.ink_muted, theme.background, 4.5),
        ("inkMuted on surfaceRaised", theme.ink_muted, theme.surface_raised, 4.5),
        ("inkSubtle on surface", theme.ink_subtle, theme.surface, 4.5),
        ("accentInk on accent", theme.accent_ink, theme.accent, 4.5),
        ("focus on surface", theme.focus, theme.surface, 3.0),
        ("focus on background", theme.focus, theme.background, 3.0),
        ("lyricActive on surface", theme.lyric_active, theme.surface, 4.5),
        ("lyricIdle on surface", theme.lyric_idle, theme.surface, 4.5),
    ];
    for (name, foreground, background, minimum) in checks {
        let ratio = contrast_ratio(channel(foreground), channel(background));
        assert!(
            ratio >= minimum,
            "{name} is {ratio:.2}:1 for {seed:?} in {mode:?} at contrast {contrast}"
        );
    }
}

#[test]
fn always_readable() {
    let mut rng = Rng::new(0x5448_4D30);
    for index in 0..5_000 {
        let seed = Rgb::new(rng.byte(), rng.byte(), rng.byte());
        let contrast = [0, 50, 100][(index % 3) as usize];
        for mode in MODES {
            assert_readable(seed, mode, contrast);
        }
    }
}

#[test]
fn amoled_is_black() {
    let mut rng = Rng::new(0x0A);
    let mut seeds = vec![BRAND_SEED, Rgb::new(0, 0, 0), Rgb::new(255, 255, 255)];
    for _ in 0..40 {
        seeds.push(Rgb::new(rng.byte(), rng.byte(), rng.byte()));
    }
    for seed in seeds {
        for contrast in [0, 50, 100] {
            let theme = tokens(seed, ResolvedMode::Amoled, contrast);
            assert_eq!(theme.background, Rgba(0xFF), "seed {seed:?}");
            assert_eq!(theme.background.to_string(), "#000000");
        }
    }
}

#[test]
fn brand_seed_when_nothing_plays() {
    assert_eq!(BRAND_SEED, Rgb::new(0xE9, 0xB4, 0x4C));
    assert_eq!(BRAND_SEED.to_u32(), 0xE9B44C);
    let empty = palette(&[], 0, 0);
    assert_eq!(empty.seed, BRAND_SEED);
    assert_eq!(empty.swatches, vec![BRAND_SEED]);
}

#[test]
fn grey_cover_gets_neutral_theme() {
    let pixels = grey_cover(160);
    let colours = palette(&pixels, 160, 160);
    let seed = colours.seed;
    assert!(spread(seed) <= 3, "seed {seed:?} is not neutral");
    for swatch in &colours.swatches {
        assert!(spread(*swatch) <= 4, "swatch {swatch:?} is not neutral");
    }
    for mode in MODES {
        let theme = tokens(seed, mode, 50);
        let neutral = [
            ("background", theme.background),
            ("surface", theme.surface),
            ("surfaceRaised", theme.surface_raised),
            ("border", theme.border),
            ("ink", theme.ink),
            ("inkMuted", theme.ink_muted),
            ("inkSubtle", theme.ink_subtle),
            ("accent", theme.accent),
            ("accentInk", theme.accent_ink),
            ("accentSoft", theme.accent_soft),
            ("focus", theme.focus),
        ];
        for (name, colour) in neutral {
            let colour = channel(colour);
            assert!(spread(colour) <= 2, "{name} {colour:?} picked up a tint in {mode:?}");
            assert!(
                u16::from(colour.r) <= u16::from(colour.g) + 2 && u16::from(colour.r) <= u16::from(colour.b) + 2,
                "{name} {colour:?} turned pink in {mode:?}"
            );
        }
    }
}

#[test]
fn neutral_theme_is_grey_and_its_button_is_clear() {
    for mode in MODES {
        let theme = tokens(NEUTRAL_SEED, mode, 0);
        assert!(spread(channel(theme.accent)) <= 2);
        let button = contrast_ratio(channel(theme.accent), channel(theme.surface));
        assert!(button >= 10.0, "{button} in {mode:?}");
    }
}

#[test]
fn sheets_let_the_cover_through() {
    let alpha = |colour: Rgba| colour.0 & 0xff;
    for mode in MODES {
        for seed in [Rgb::new(0xDB, 0x38, 0x86), NEUTRAL_SEED, BRAND_SEED] {
            let theme = tokens(seed, mode, 0);
            assert!(alpha(theme.veil) < alpha(theme.sheet) && alpha(theme.sheet) < alpha(theme.sheet_strong));
            assert!(alpha(theme.sheet_strong) < 0xff);
            assert!(alpha(theme.hover) < alpha(theme.press));
            let soft = contrast_ratio(channel(theme.accent_soft_ink), channel(theme.accent_soft));
            assert!(soft >= 4.5, "{soft} in {mode:?}");
        }
    }
}

#[test]
fn same_cover_same_theme() {
    for seed in [0u64, 1, 7, 42, 0xDEAD_BEEF, 0x0A11_CE55] {
        let base = cover(seed, 128);
        let first = palette(&base, 128, 128);
        assert_eq!(first, palette(&base, 128, 128), "palette changed for {seed}");
        let themes: Vec<ThemeTokens> = MODES.iter().map(|&mode| tokens(first.seed, mode, 50)).collect();
        let source = RgbaImage::from_raw(128, 128, base).expect("cover buffer size");
        let rescaled = [
            (
                "nearest x2",
                image::imageops::resize(&source, 256, 256, FilterType::Nearest),
            ),
            (
                "triangle x2",
                image::imageops::resize(&source, 256, 256, FilterType::Triangle),
            ),
            (
                "triangle 96",
                image::imageops::resize(&source, 96, 96, FilterType::Triangle),
            ),
        ];
        for (label, scaled) in rescaled {
            let (width, height) = scaled.dimensions();
            let colours = palette(scaled.as_raw(), width, height);
            assert_eq!(colours.seed, first.seed, "seed changed after {label} for {seed}");
            for (mode, before) in MODES.iter().zip(&themes) {
                assert_eq!(
                    tokens(colours.seed, *mode, 50),
                    *before,
                    "theme changed after {label} for {seed} in {mode:?}"
                );
            }
        }
    }
}

#[test]
fn is_fast() {
    let pixels = cover(0xFA57, 512);
    let start = Instant::now();
    let colours = palette(&pixels, 512, 512);
    let elapsed = start.elapsed();
    assert!(!colours.swatches.is_empty());
    if !cfg!(debug_assertions) {
        assert!(elapsed < Duration::from_millis(15), "palette(512x512) took {elapsed:?}");
    }
}

#[test]
fn contrast_helpers() {
    let black = Rgb::new(0, 0, 0);
    let white = Rgb::new(255, 255, 255);
    assert!((contrast_ratio(black, white) - 21.0).abs() < 0.01);
    let grey = Rgb::new(120, 120, 120);
    assert!((contrast_ratio(grey, grey) - 1.0).abs() < 1e-6);
    let darker = ensure_contrast(Rgb::new(120, 120, 120), Rgb::new(118, 118, 118), 4.5);
    assert!(contrast_ratio(darker, Rgb::new(118, 118, 118)) >= 4.5);
    let lighter = ensure_contrast(Rgb::new(240, 230, 200), white, 4.5);
    assert!(contrast_ratio(lighter, white) >= 4.5);
    assert_eq!(ensure_contrast(black, white, 4.5), black);
}

#[test]
fn themes_contact_sheet() {
    const CELL_WIDTH: u32 = 360;
    const CELL_HEIGHT: u32 = 230;
    const COLUMNS: u32 = 4;
    const ROWS: u32 = 6;
    const COVER_SIZE: u32 = 160;
    let width = (COLUMNS * CELL_WIDTH) as usize;
    let height = (ROWS * CELL_HEIGHT) as usize;
    let mut sheet = vec![0u8; width * height * 4];
    for index in 0..24u32 {
        let cover_pixels = cover(0x7A3C_0000 + u64::from(index) * 0x9E37, COVER_SIZE);
        let colours = palette(&cover_pixels, COVER_SIZE, COVER_SIZE);
        let mode = MODES[(index % 3) as usize];
        let contrast = [0u8, 50, 100][((index / 3) % 3) as usize];
        let theme = tokens(colours.seed, mode, contrast);
        let x0 = ((index % COLUMNS) * CELL_WIDTH) as usize;
        let y0 = ((index / COLUMNS) * CELL_HEIGHT) as usize;
        fill_rect(
            &mut sheet,
            width,
            x0,
            y0,
            CELL_WIDTH as usize,
            CELL_HEIGHT as usize,
            theme.background,
        );
        blit(&mut sheet, width, x0 + 16, y0 + 18, &cover_pixels, COVER_SIZE as usize);
        for (slot, swatch) in colours.swatches.iter().enumerate() {
            fill_rect(
                &mut sheet,
                width,
                x0 + 16 + slot * 20,
                y0 + 186,
                16,
                16,
                Rgba::from(*swatch),
            );
        }
        let px = x0 + 192;
        let py = y0 + 18;
        fill_rect(&mut sheet, width, px - 1, py - 1, 154, 194, theme.border);
        fill_rect(&mut sheet, width, px, py, 152, 192, theme.surface);
        fill_rect(&mut sheet, width, px + 8, py + 8, 136, 38, theme.surface_raised);
        fill_rect(&mut sheet, width, px + 16, py + 18, 96, 7, theme.ink);
        fill_rect(&mut sheet, width, px + 16, py + 30, 70, 5, theme.ink_muted);
        fill_rect(&mut sheet, width, px + 8, py + 54, 100, 6, theme.ink);
        fill_rect(&mut sheet, width, px + 8, py + 64, 80, 4, theme.ink_muted);
        fill_rect(&mut sheet, width, px + 8, py + 71, 60, 3, theme.ink_subtle);
        fill_rect(&mut sheet, width, px + 6, py + 82, 74, 30, theme.focus);
        fill_rect(&mut sheet, width, px + 8, py + 84, 70, 26, theme.accent);
        fill_rect(&mut sheet, width, px + 18, py + 94, 40, 5, theme.accent_ink);
        fill_rect(&mut sheet, width, px + 90, py + 84, 54, 26, theme.selection);
        fill_rect(&mut sheet, width, px + 98, py + 94, 32, 5, theme.ink);
        fill_rect(&mut sheet, width, px + 8, py + 120, 44, 18, theme.accent_soft);
        fill_rect(&mut sheet, width, px + 14, py + 127, 26, 4, theme.ink);
        fill_rect(&mut sheet, width, px + 60, py + 120, 16, 16, theme.positive);
        fill_rect(&mut sheet, width, px + 80, py + 120, 16, 16, theme.warning);
        fill_rect(&mut sheet, width, px + 100, py + 120, 16, 16, theme.danger);
        fill_rect(&mut sheet, width, px + 8, py + 146, 64, 5, theme.lyric_active);
        fill_rect(&mut sheet, width, px + 8, py + 154, 50, 4, theme.lyric_idle);
        for (band, colour) in [theme.viz1, theme.viz2, theme.viz3].into_iter().enumerate() {
            let bar = 12 + band * 4;
            fill_rect(&mut sheet, width, px + 96 + band * 14, py + 178 - bar, 8, bar, colour);
        }
    }
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"));
    fs::create_dir_all(folder).expect("target tmp folder");
    let path = folder.join("themes.png");
    image::save_buffer(
        &path,
        &sheet,
        width as u32,
        height as u32,
        image::ExtendedColorType::Rgba8,
    )
    .expect("save contact sheet");
    assert!(fs::metadata(&path).expect("contact sheet file").len() > 0);
}
