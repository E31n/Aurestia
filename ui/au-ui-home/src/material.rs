//! Resolved skin material. The extra SVG is needed only for a bevel or more than two colour stops.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::Arc;

use au_contracts::home::{Corner, Edge, FontRef};
use au_contracts::theme::Rgba;
use au_theme::skin::{DrawnPaint, DrawnTile, ResolvedSkin, packed_skins};
use au_ui_kit::drawing::drawing;
use au_ui_kit::visualizer::{DisplayFrame, Style, spectrum};
use au_ui_kit::{Tokens, colour, font_family};
use gpui_kit::{
    App, Bounds, BoxShadow, Div, Global, Image, ImageFormat, ObjectFit, ParentElement as _, Pixels, Styled as _,
    StyledImage as _, Window, canvas, div, img, linear_color_stop, linear_gradient, point, px, size,
};

use crate::card;

#[derive(Default)]
struct Fonts(HashSet<(&'static str, String)>);

impl Global for Fonts {}

pub(crate) fn family(font: &FontRef, folder: Option<&str>, cx: &mut App) -> String {
    let Some(file) = &font.file else {
        return font_family().into();
    };
    if let Some(skin) = packed_skins().iter().find(|s| Some(s.folder) == folder)
        && let Some(bytes) = skin.file(file)
        && cx.default_global::<Fonts>().0.insert((skin.folder, file.clone()))
        && let Err(error) = cx.text_system().add_fonts(vec![Cow::Borrowed(bytes)])
    {
        tracing::warn!(%error, "could not load lobby font");
    }
    if font.family.is_empty() {
        font_family().into()
    } else {
        font.family.clone()
    }
}

pub(crate) fn paint(color: Rgba) -> (String, f32) {
    (format!("#{:06x}", color.0 >> 8), (color.0 & 255) as f32 / 255.)
}

fn vector(look: &DrawnTile, bounds: Bounds<Pixels>, unit: f32) -> Arc<Image> {
    let w = bounds.size.width.as_f32().clamp(1., 4096.);
    let h = bounds.size.height.as_f32().clamp(1., 4096.);
    let r = (look.corner_size * unit).clamp(0., w.min(h) / 2.);
    let mut data = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">"#);
    let (fill, opacity) = match &look.fill {
        DrawnPaint::Solid(color) => paint(*color),
        DrawnPaint::Linear { angle, stops } => {
            let (x, y) = angle.to_radians().sin_cos();
            let half = (x.abs() * w + y.abs() * h) / 2.;
            let (dx, dy) = (x * half, -y * half);
            let _ = write!(
                data,
                r#"<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="{}" y1="{}" x2="{}" y2="{}">"#,
                w / 2. - dx,
                h / 2. - dy,
                w / 2. + dx,
                h / 2. + dy
            );
            for stop in stops {
                let (color, alpha) = paint(stop.color);
                let _ = write!(
                    data,
                    r#"<stop offset="{}" stop-color="{color}" stop-opacity="{alpha}"/>"#,
                    stop.at
                );
            }
            data.push_str("</linearGradient></defs>");
            ("url(#g)".into(), 1.)
        }
    };
    if look.corner == Corner::Cut {
        let (right, bottom) = (w - r, h - r);
        let _ = write!(
            data,
            r#"<path d="M{r} 0H{right}L{w} {r}V{bottom}L{right} {h}H{r}L0 {bottom}V{r}Z" "#
        );
    } else {
        let radius = if look.corner == Corner::Round { r } else { 0. };
        let _ = write!(data, r#"<rect width="{w}" height="{h}" rx="{radius}" "#);
    }
    if let Some(border) = &look.border {
        let (color, alpha) = paint(border.color);
        let _ = write!(
            data,
            r#"stroke="{color}" stroke-opacity="{alpha}" stroke-width="{}" "#,
            border.width * unit * 2.
        );
    }
    let _ = write!(data, r#"fill="{fill}" fill-opacity="{opacity}"/></svg>"#);
    Arc::new(Image::from_bytes(ImageFormat::Svg, data.into_bytes()))
}

/// The material of a card with a shape of its own.
fn texture<'a>(look: &'a DrawnTile, folder: Option<&str>) -> Option<card::Texture<'a>> {
    let texture = look.texture.as_ref()?;
    let skin = packed_skins().iter().find(|skin| Some(skin.folder) == folder)?;
    Some(card::Texture {
        bytes: skin.file(&texture.file)?,
        mime: match texture.file.rsplit('.').next() {
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("webp") => "image/webp",
            _ => "image/png",
        },
        name: &texture.file,
        opacity: texture.opacity,
        tile: texture.tile,
    })
}

pub(crate) fn surface(
    look: &DrawnTile,
    bounds: Bounds<Pixels>,
    unit: f32,
    folder: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    if card::special(look) {
        let texture = texture(look, folder);
        return card::face(look, bounds, unit, texture.as_ref(), window, cx);
    }
    let radius = px(if look.corner == Corner::Round {
        look.corner_size * unit
    } else {
        0.
    });
    let mut base = div().absolute().inset_0().rounded(radius);
    if look.shadow > 0. {
        let depth = px(look.shadow * unit);
        let mut shadow = BoxShadow::new(px(0.), depth, Tokens::get(cx).scrim);
        shadow.blur_radius = depth * 2.;
        base = base.shadow(vec![shadow]);
    }
    let mut face = div().absolute().inset_0().rounded(radius);
    let native =
        look.corner != Corner::Cut && !matches!(&look.fill, DrawnPaint::Linear { stops,.. } if stops.len() != 2);
    if native {
        face = match &look.fill {
            DrawnPaint::Solid(color) => face.bg(colour(*color).opacity(if look.frosted { GLASS } else { 1. })),
            DrawnPaint::Linear { angle, stops } => face.bg(linear_gradient(
                *angle,
                linear_color_stop(colour(stops[0].color), stops[0].at),
                linear_color_stop(colour(stops[1].color), stops[1].at),
            )),
        };
        if let Some(edge) = &look.border {
            face = face.border(px(edge.width * unit)).border_color(colour(edge.color));
        }
    } else {
        // Everything but the size, so that a tile which grows can show the last one until it stands still.
        let identity = format!(
            "{:?} {:?} {} {:?}",
            look.fill, look.corner, look.corner_size, look.border
        );
        let svg = |_, _| String::from_utf8_lossy(vector(look, bounds, unit).bytes()).into_owned();
        if let Some(drawing) = drawing(identity, bounds.size, svg, window, cx) {
            face = face.child(drawing.element());
        }
    }
    base = base.child(face);
    if let Some(texture) = &look.texture
        && let Some(bytes) = folder
            .and_then(|dir| packed_skins().iter().find(|s| s.folder == dir))
            .and_then(|skin| skin.file(&texture.file))
    {
        let format = match texture.file.rsplit('.').next() {
            Some("jpg" | "jpeg") => ImageFormat::Jpeg,
            Some("webp") => ImageFormat::Webp,
            _ => ImageFormat::Png,
        };
        let picture = Arc::new(Image::from_bytes(format, bytes.to_vec()));
        let layer = div().absolute().inset_0().overflow_hidden().opacity(texture.opacity);
        if !texture.tile {
            base = base.child(layer.child(img(picture).size_full().object_fit(ObjectFit::Cover).rounded(radius)));
        } else if let Some(texture) = picture.use_render_image(window, cx) {
            base = base.child(
                layer.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let native = texture.size(0);
                            let (w, h) = (native.width.0.max(1) as f32, native.height.0.max(1) as f32);
                            let cols = (bounds.size.width.as_f32() / w).ceil() as usize;
                            let rows = (bounds.size.height.as_f32() / h).ceil() as usize;
                            // Bound the cost of very small textures in a user skin.
                            for index in 0..cols.saturating_mul(rows).min(4096) {
                                let offset = point(px((index % cols) as f32 * w), px((index / cols) as f32 * h));
                                let image = Bounds {
                                    origin: bounds.origin + offset,
                                    size: size(px(w), px(h)),
                                };
                                if window
                                    .paint_image(bounds, image, radius.into(), texture.clone(), 0, false)
                                    .is_err()
                                {
                                    break;
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
            );
        }
    }
    base
}

/// Glass is thinner than a sheet over text: here only a blurred picture lies behind it.
const GLASS: f32 = 0.8;

struct Pulse;

impl Style for Pulse {
    fn paint(
        &self,
        frame: &DisplayFrame,
        bounds: Bounds<Pixels>,
        _: u8,
        sensitivity: f32,
        colors: [gpui_kit::Hsla; 3],
        window: &mut Window,
    ) {
        let bass = frame.bars().iter().take(8).copied().fold(0., f32::max);
        let mut ink = colors[0];
        ink.l = (ink.l * (1. + 0.12 * (bass * sensitivity).clamp(0., 1.))).min(1.);
        window.paint_quad(gpui_kit::fill(bounds, ink));
    }
}

pub(crate) fn bar(skin: &ResolvedSkin, look: &DrawnTile, unit: f32, tempo: crate::Tempo) -> Option<Div> {
    let over = px(-skin.bar.overhang * unit);
    let thickness = px(skin.bar.thickness * unit);
    let ink = colour(look.accent);
    let mut line = div().absolute().bg(ink);
    if tempo.playing && tempo.pulse > 0. {
        line = line.child(spectrum(Pulse, 1, tempo.pulse, Some([ink; 3])));
    }
    Some(match skin.bar.edge {
        Edge::Top => line.left(over).right(over).top_0().h(thickness),
        Edge::Bottom => line.left(over).right(over).bottom_0().h(thickness),
        Edge::Left => line.top(over).bottom(over).left_0().w(thickness),
        Edge::Right => line.top(over).bottom(over).right_0().w(thickness),
        _ => return None,
    })
}
