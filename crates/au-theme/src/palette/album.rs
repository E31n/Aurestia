//! Cover source and spectrum colours adapted from sympHH. See NOTICE.md.
// Copyright (C) Ichi-Kawaii

use material_colors::color::Rgb as MaterialRgb;
use material_colors::hct::Hct;
use material_colors::quantize::{Quantizer, QuantizerCelebi};
use material_colors::score::Score;

use super::{Rgb, from_material};

/// Material chooses a seed for controls. The spectrum instead follows colours
/// present in the picture, including white and grey on muted covers.
#[derive(Clone, Copy, Debug)]
pub struct Album {
    pub source: Rgb,
    pub single: Rgb,
    pub gradient: [Rgb; 3],
}

impl Album {
    /// Supply a small thumbnail, sampled once when the current artwork changes.
    pub fn from_pixels(pixels: impl Iterator<Item = Rgb>, dark: bool) -> Option<Self> {
        let pixels: Vec<_> = pixels.map(super::to_material).collect();
        if pixels.is_empty() {
            return None;
        }
        let clusters = QuantizerCelebi::quantize(&pixels, 128).color_to_count;
        let mut source = *Score::score(&clusters, None, None, None).first()?;
        // Small, vivid details can be the only colour on an otherwise grey sleeve.
        if Hct::new(source).get_chroma() < 20. {
            let vivid: Vec<_> = pixels
                .iter()
                .copied()
                .filter(|&pixel| {
                    let hct = Hct::new(pixel);
                    hct.get_chroma() >= 36. && (12.0..=92.0).contains(&hct.get_tone())
                })
                .collect();
            if vivid.len() * 400 >= pixels.len() {
                source = material_colors::image::extract_color(&vivid);
            }
        }
        let shades = clusters
            .into_iter()
            .filter_map(|(rgb, count)| Shade::new(rgb, f64::from(count) / pixels.len() as f64));
        let single = readable(Hct::new(source), dark);
        Some(Self {
            source: from_material(source),
            single: from_material(single.into()),
            gradient: spectrum(shades.collect(), dark),
        })
    }
}

struct Shade {
    color: Hct,
    point: [f64; 3],
    share: f64,
}

impl Shade {
    fn new(rgb: MaterialRgb, share: f64) -> Option<Self> {
        let color = Hct::new(rgb);
        let angle = color.get_hue().to_radians();
        let radius = color.get_chroma();
        let tone = color.get_tone();
        (tone >= 12.).then_some(Self {
            color,
            point: [radius * angle.cos(), radius * angle.sin(), tone * 0.7],
            share,
        })
    }

    fn distance(&self, other: &Self) -> f64 {
        self.point
            .iter()
            .zip(other.point)
            .map(|(a, b)| (a - b).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    fn neutral(&self) -> bool {
        self.color.get_chroma() < 10.
    }

    fn weight(&self) -> f64 {
        self.share * (self.color.get_chroma() + 6.)
    }
}

fn readable(hct: Hct, dark: bool) -> Hct {
    let (low, high) = if dark { (56., 92.) } else { (28., 55.) };
    Hct::from(hct.get_hue(), hct.get_chroma(), hct.get_tone().clamp(low, high))
}

fn spectrum(mut shades: Vec<Shade>, dark: bool) -> [Rgb; 3] {
    let by_weight = |a: &Shade, b: &Shade| b.weight().total_cmp(&a.weight());
    shades.sort_by(by_weight);
    let mut groups: Vec<Shade> = Vec::new();
    for shade in shades {
        let nearest = groups
            .iter_mut()
            .filter(|g| g.neutral() == shade.neutral())
            .min_by(|a, b| a.distance(&shade).total_cmp(&b.distance(&shade)));
        match nearest {
            Some(group) if group.distance(&shade) < 22. => group.share += shade.share,
            _ => groups.push(shade),
        }
    }
    groups.sort_by(by_weight);
    let visible = |g: &Shade| g.share >= if g.color.get_chroma() >= 30. { 0.01 } else { 0.03 };
    if groups.iter().any(visible) {
        groups.retain(visible);
    } else {
        groups.truncate(1);
    }
    let (mut grey, mut colors): (Vec<_>, Vec<_>) = groups.into_iter().partition(Shade::neutral);
    grey.sort_by(|a, b| b.share.total_cmp(&a.share));
    // The renderer takes three stops. Prefer distinct hues over several similar shades.
    let mut chosen: Vec<Shade> = Vec::new();
    while chosen.len() < 3 && !colors.is_empty() {
        let score = |shade: &Shade| shade.weight() * chosen.iter().map(|g| shade.distance(g)).fold(60., f64::min);
        let Some(index) = (0..colors.len()).max_by(|&i, &j| score(&colors[i]).total_cmp(&score(&colors[j]))) else {
            break;
        };
        chosen.push(colors.swap_remove(index));
    }
    let neutrals = match chosen.len() {
        0 => 3,
        1 => 1,
        _ => 0,
    };
    chosen.extend(grey.into_iter().take(neutrals));
    let mut stops: Vec<_> = chosen.into_iter().map(|shade| readable(shade.color, dark)).collect();
    stops.sort_by(|a, b| a.get_hue().total_cmp(&b.get_hue()));
    let first = stops
        .first()
        .copied()
        .unwrap_or_else(|| Hct::from(0., 0., if dark { 80. } else { 40. }));
    let second = stops.get(1).copied().unwrap_or_else(|| {
        let mid = if dark { 74. } else { 41.5 };
        let adjustment = if first.get_tone() > mid { -24. } else { 24. };
        Hct::from(first.get_hue(), first.get_chroma(), first.get_tone() + adjustment)
    });
    [first, second, stops.get(2).copied().unwrap_or(first)].map(|color| from_material(color.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_vivid_detail_and_pale_background_serve_different_roles() {
        let mut cover = vec![Rgb::new(250, 247, 246); 1024];
        cover[..6].fill(Rgb::new(200, 15, 170));
        let album = Album::from_pixels(cover.into_iter(), true).expect("sampled album");
        assert!(album.gradient.iter().all(|c| c.r.abs_diff(c.g) < 15));
        assert_ne!(album.gradient[0], album.gradient[1]);
        assert!(Album::from_pixels(std::iter::empty(), false).is_none());
    }
}
