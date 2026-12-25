//! A card that is more than a rectangle: it leans, its edge is torn, or light runs along the inside of it. It is one
//! drawing, so that border, material and shadow all follow the same shape.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::hash::{DefaultHasher, Hash as _, Hasher as _};
use std::io::Cursor;
use std::sync::Arc;

use au_contracts::home::{Corner, Point};
use au_theme::skin::{DrawnPaint, DrawnTile};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_kit::{
    App, Bounds, Div, Global, Image, ImageFormat, ObjectFit, ParentElement as _, Pixels, RenderImage, Styled as _,
    StyledImage as _, Window, div, img, px,
};

use crate::material::paint;

type At = (f32, f32);

/// More than the tiles of two lobbies.
const KEPT: usize = 128;

/// Finished cards by what is drawn, and the last picture of each look for as long as another size is being drawn.
#[derive(Default)]
struct Cards {
    images: HashMap<u64, Arc<Image>>,
    order: VecDeque<u64>,
    last: HashMap<u64, Arc<RenderImage>>,
}

impl Global for Cards {}

pub(crate) struct Texture<'a> {
    pub bytes: &'a [u8],
    pub mime: &'static str,
    pub name: &'a str,
    pub opacity: f32,
    pub tile: bool,
}

pub(crate) fn special(look: &DrawnTile) -> bool {
    look.lean.is_some() || look.glow.is_some() || look.corner == Corner::Torn
}

/// The largest shift of a corner, in units.
pub(crate) fn reach(lean: Option<&[Point; 4]>) -> f32 {
    lean.into_iter()
        .flatten()
        .map(|corner| corner.x.abs().max(corner.y.abs()))
        .fold(0., f32::max)
}

/// What the content loses at the left, top, right and bottom because the card leans in there. Above and below only
/// what both ends of the edge take away: words seldom reach into a corner.
pub(crate) fn inside(look: &DrawnTile, unit: f32) -> (f32, f32, f32, f32) {
    let Some([a, b, c, d]) = look.lean else {
        return (0., 0., 0., 0.);
    };
    (
        a.x.max(d.x).max(0.) * unit,
        a.y.min(b.y).max(0.) * unit,
        (-b.x).max(-c.x).max(0.) * unit,
        (-c.y).min(-d.y).max(0.) * unit,
    )
}

/// The same shape in the colour of the words, to show that the tile feels the pointer.
pub(crate) fn shade(look: &DrawnTile) -> DrawnTile {
    DrawnTile {
        fill: DrawnPaint::Solid(look.ink),
        border: None,
        texture: None,
        glow: None,
        shadow: 0.,
        // Also without a lean it has to be drawn the same way.
        lean: Some(look.lean.unwrap_or_default()),
        ..look.clone()
    }
}

fn corners(look: &DrawnTile, w: f32, h: f32, unit: f32) -> [At; 4] {
    let lean = look.lean.unwrap_or_default();
    let [a, b, c, d] = lean.map(|corner| (corner.x * unit, corner.y * unit));
    [a, (w + b.0, b.1), (w + c.0, h + c.1), (d.0, h + d.1)]
}

/// The same for the same place, between -1 and 1, so that a torn edge does not crawl.
fn noise(i: u32, j: u32) -> f32 {
    let x = i
        .wrapping_mul(374_761_393)
        .wrapping_add(j.wrapping_mul(668_265_263))
        .wrapping_add(1_274_126_177);
    let x = (x ^ (x >> 13)).wrapping_mul(1_274_126_177);
    ((x ^ (x >> 16)) & 0xffff) as f32 / 32767.5 - 1.
}

fn torn(corners: &[At; 4], rough: f32, unit: f32) -> String {
    let mut path = String::new();
    for edge in 0..4_u32 {
        let (a, b) = (corners[edge as usize], corners[(edge as usize + 1) % 4]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let length = dx.hypot(dy).max(1.);
        let steps = (length / (0.45 * unit)).round().clamp(2., 160.) as u32;
        for step in 0..steps {
            let t = step as f32 / steps as f32;
            // Small teeth on larger waves. A corner itself stays where it is.
            let waves = noise(edge, step) * 0.55 + noise(edge + 7, step / 4) * 0.8;
            let out = if step == 0 { 0. } else { waves * rough } - rough * 0.3;
            let command = if path.is_empty() { 'M' } else { 'L' };
            let _ = write!(
                path,
                "{command}{:.1} {:.1}",
                a.0 + dx * t + dy / length * out,
                a.1 + dy * t - dx / length * out
            );
        }
    }
    path.push('Z');
    path
}

fn outline(look: &DrawnTile, w: f32, h: f32, unit: f32) -> String {
    let corners = corners(look, w, h, unit);
    let size = (look.corner_size * unit).clamp(0., w.min(h) / 2.);
    if look.corner == Corner::Torn {
        return torn(&corners, size, unit);
    }
    let mut path = String::new();
    for i in 0..4 {
        let (p, before, after) = (corners[i], corners[(i + 3) % 4], corners[(i + 1) % 4]);
        let command = if i == 0 { 'M' } else { 'L' };
        if size <= 0. || look.corner == Corner::Square {
            let _ = write!(path, "{command}{:.2} {:.2}", p.0, p.1);
            continue;
        }
        let towards = |to: At| {
            let (dx, dy) = (to.0 - p.0, to.1 - p.1);
            let t = (size / dx.hypot(dy).max(1.)).min(0.5);
            (p.0 + dx * t, p.1 + dy * t)
        };
        let (from, to) = (towards(before), towards(after));
        let _ = write!(path, "{command}{:.2} {:.2}", from.0, from.1);
        if look.corner == Corner::Round {
            let _ = write!(path, "Q{:.2} {:.2} {:.2} {:.2}", p.0, p.1, to.0, to.1);
        } else {
            let _ = write!(path, "L{:.2} {:.2}", to.0, to.1);
        }
    }
    path.push('Z');
    path
}

/// How far shadow and corners go beyond the tile, in pixels.
fn margin(look: &DrawnTile, unit: f32) -> f32 {
    let rough = if look.corner == Corner::Torn {
        look.corner_size
    } else {
        0.
    };
    (look.shadow.max(0.) * 3. + reach(look.lean.as_ref()) + rough) * unit + 2.
}

fn fill(look: &DrawnTile, w: f32, h: f32, defs: &mut String) -> (String, f32) {
    let (angle, stops) = match &look.fill {
        DrawnPaint::Solid(color) => return paint(*color),
        DrawnPaint::Linear { angle, stops } => (angle, stops),
    };
    let (x, y) = angle.to_radians().sin_cos();
    let half = (x.abs() * w + y.abs() * h) / 2.;
    let (dx, dy) = (x * half, -y * half);
    let _ = write!(
        defs,
        r#"<linearGradient id="g" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">"#,
        w / 2. - dx,
        h / 2. - dy,
        w / 2. + dx,
        h / 2. + dy
    );
    for stop in stops {
        let (color, alpha) = paint(stop.color);
        let _ = write!(
            defs,
            r#"<stop offset="{}" stop-color="{color}" stop-opacity="{alpha}"/>"#,
            stop.at
        );
    }
    defs.push_str("</linearGradient>");
    ("url(#g)".into(), 1.)
}

/// Where the data of the material goes. The key of a card is made without it: it is long and has a name.
const DATA: &str = "@material";

fn material(texture: &Texture, [x, y, w, h]: [f32; 4], defs: &mut String) -> String {
    let opacity = texture.opacity;
    if !texture.tile {
        return format!(
            r#"<image x="{x}" y="{y}" width="{w}" height="{h}" preserveAspectRatio="xMidYMid slice" opacity="{opacity}" xlink:href="{DATA}"/>"#
        );
    }
    let size = image::ImageReader::new(Cursor::new(texture.bytes))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok());
    let Some((tw, th)) = size else { return String::new() };
    let _ = write!(
        defs,
        r#"<pattern id="t" patternUnits="userSpaceOnUse" width="{tw}" height="{th}"><image width="{tw}" height="{th}" xlink:href="{DATA}"/></pattern>"#
    );
    format!(r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" opacity="{opacity}" fill="url(#t)"/>"#)
}

fn drawing(look: &DrawnTile, w: f32, h: f32, unit: f32, texture: Option<&Texture>, density: f32) -> String {
    let shape = outline(look, w, h, unit);
    let space = margin(look, unit);
    let (wide, high) = (w + 2. * space, h + 2. * space);
    let mut defs = format!(r#"<clipPath id="c"><path d="{shape}"/></clipPath>"#);
    let mut body = String::new();
    if look.shadow > 0. {
        let depth = look.shadow * unit;
        let _ = write!(
            defs,
            r#"<filter id="b" x="-20%" y="-30%" width="140%" height="160%"><feGaussianBlur stdDeviation="{depth}"/></filter>"#
        );
        let _ = write!(
            body,
            r##"<path d="{shape}" transform="translate(0 {depth})" fill="#000" fill-opacity=".45" filter="url(#b)"/>"##
        );
    }
    let (ink, alpha) = fill(look, w, h, &mut defs);
    let _ = write!(body, r#"<path d="{shape}" fill="{ink}" fill-opacity="{alpha}"/>"#);
    body.push_str(r#"<g clip-path="url(#c)">"#);
    if let Some(texture) = texture {
        body.push_str(&material(texture, [-space, -space, wide, high], &mut defs));
    }
    if let Some(glow) = &look.glow {
        let (color, alpha) = paint(glow.color);
        let width = glow.width * unit;
        let _ = write!(
            defs,
            r#"<filter id="l" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="{}"/></filter>"#,
            width * 0.42
        );
        let _ = write!(
            body,
            r#"<path d="{shape}" fill="none" stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}" filter="url(#l)"/>"#,
            width * 1.25
        );
    }
    if let Some(border) = &look.border {
        let (color, alpha) = paint(border.color);
        let _ = write!(
            body,
            r#"<path d="{shape}" fill="none" stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}"/>"#,
            border.width * unit * 2.
        );
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{}" height="{}" viewBox="{} {} {wide} {high}"><defs>{defs}</defs>{body}</g></svg>"#,
        wide * density,
        high * density,
        -space,
        -space
    )
}

fn hash(parts: &[&str]) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

fn keep(key: u64, svg: &str, texture: Option<&Texture>, cx: &mut App) -> Arc<Image> {
    if let Some(image) = cx.default_global::<Cards>().images.get(&key) {
        return image.clone();
    }
    let data = texture.map_or_else(String::new, |t| {
        format!("data:{};base64,{}", t.mime, STANDARD.encode(t.bytes))
    });
    let image = Arc::new(Image::from_bytes(
        ImageFormat::Svg,
        svg.replace(DATA, &data).into_bytes(),
    ));
    let cards = cx.default_global::<Cards>();
    cards.images.insert(key, image.clone());
    cards.order.push_back(key);
    let old = if cards.order.len() > KEPT {
        cards.order.pop_front().and_then(|key| cards.images.remove(&key))
    } else {
        None
    };
    if let Some(old) = old {
        old.remove_asset(cx);
    }
    image
}

pub(crate) fn face(
    look: &DrawnTile,
    bounds: Bounds<Pixels>,
    unit: f32,
    texture: Option<&Texture>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let w = bounds.size.width.as_f32().clamp(1., 4096.).round();
    let h = bounds.size.height.as_f32().clamp(1., 4096.).round();
    // GPUI draws a picture of this kind twice as large as it says it is. No more than the screen can show.
    let density = window.scale_factor() / 2.;
    let svg = drawing(look, w, h, unit, texture, density);
    let name = texture.map_or("", |t| t.name);
    let key = hash(&[&svg, name]);
    let image = keep(key, &svg, texture, cx);
    let shown = format!("{:?}{:?}{:?}{name}", look.fill, look.lean, look.corner);
    let slot = hash(&[&shown]);
    let ready = image.use_render_image(window, cx);
    let last = &mut cx.default_global::<Cards>().last;
    let picture = if let Some(ready) = ready {
        if last.len() > KEPT {
            last.clear();
        }
        last.insert(slot, ready.clone());
        Some(ready)
    } else {
        last.get(&slot).cloned()
    };
    let space = px(-margin(look, unit));
    let mut face = div().absolute().left(space).right(space).top(space).bottom(space);
    if let Some(picture) = picture {
        face = face.child(img(picture).size_full().object_fit(ObjectFit::Fill));
    }
    face
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_torn_edge_is_the_same_every_time() {
        let corners = [(0., 0.), (300., -8.), (300., 180.), (0., 176.)];
        let edge = torn(&corners, 4., 12.);
        assert_eq!(edge, torn(&corners, 4., 12.));
        assert!(edge.starts_with('M') && edge.ends_with('Z'));
        assert!((0..400).all(|i| (-1. ..=1.).contains(&noise(i % 4, i))));
    }

    #[test]
    fn the_content_stays_inside_a_leaning_card() {
        let skin = au_theme::skin::ResolvedSkin::new(&au_contracts::home::Skin::default(), &Default::default());
        let mut look = skin.tile(&Default::default());
        assert_eq!(inside(&look, 10.), (0., 0., 0., 0.));
        let out = [(-1., -1.), (1., 1.), (1., 1.), (-1., -1.)];
        look.lean = Some(out.map(|(x, y)| Point { x, y }));
        assert_eq!(inside(&look, 10.), (0., 0., 0., 0.));
        let into = [(1., 2.), (-2., 1.), (-1., -1.), (2., -3.)];
        look.lean = Some(into.map(|(x, y)| Point { x, y }));
        assert_eq!(inside(&look, 10.), (20., 10., 20., 10.));
    }

    #[test]
    fn the_answer_to_a_press_has_the_shape_and_no_more() {
        let skin = au_theme::skin::ResolvedSkin::new(&au_contracts::home::Skin::default(), &Default::default());
        let mut look = skin.tile(&Default::default());
        look.corner = Corner::Torn;
        look.shadow = 2.;
        let shade = shade(&look);
        assert!(special(&shade) && shade.corner == Corner::Torn);
        assert_eq!(shade.fill, DrawnPaint::Solid(look.ink));
        assert!(shade.shadow == 0. && shade.border.is_none() && shade.texture.is_none());
    }

    #[test]
    fn the_largest_shift_makes_the_room() {
        let lean = [(0., 0.5), (1., -2.5), (0., 0.), (-1., 1.)].map(|(x, y)| Point { x, y });
        assert!((reach(Some(&lean)) - 2.5).abs() < f32::EPSILON);
        assert!(reach(None).abs() < f32::EPSILON);
    }
}
